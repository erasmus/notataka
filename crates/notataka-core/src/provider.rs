//! Cleanup providers: HTTP presets and logged-in command line agents.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::cleanup::{chat_completions, CleanupError};
use crate::config::AiConfig;

pub const CLI_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Ollama,
    OpenAi,
    Anthropic,
    XAi,
    OpenRouter,
    Custom,
    Cli,
}

impl Provider {
    pub const ALL: [Provider; 7] = [
        Provider::Ollama,
        Provider::Cli,
        Provider::OpenAi,
        Provider::Anthropic,
        Provider::XAi,
        Provider::OpenRouter,
        Provider::Custom,
    ];

    pub fn parse(s: &str) -> Option<Provider> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "ollama" => Provider::Ollama,
            "openai" => Provider::OpenAi,
            "anthropic" => Provider::Anthropic,
            "xai" => Provider::XAi,
            "openrouter" => Provider::OpenRouter,
            "custom" => Provider::Custom,
            "cli" => Provider::Cli,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Provider::Ollama => "ollama",
            Provider::OpenAi => "openai",
            Provider::Anthropic => "anthropic",
            Provider::XAi => "xai",
            Provider::OpenRouter => "openrouter",
            Provider::Custom => "custom",
            Provider::Cli => "cli",
        }
    }

    pub fn label(&self, cli: Option<CliPreset>) -> &'static str {
        match (self, cli) {
            (Provider::Ollama, _) => "Local Ollama",
            (Provider::Cli, Some(CliPreset::Claude)) => "Claude Code (subscription)",
            (Provider::Cli, Some(CliPreset::Codex)) => "Codex (ChatGPT subscription)",
            (Provider::Cli, Some(CliPreset::Gemini)) => "Gemini CLI (Google account)",
            (Provider::Cli, None) => "Command line agent",
            (Provider::OpenAi, _) => "OpenAI API key",
            (Provider::Anthropic, _) => "Anthropic API key",
            (Provider::XAi, _) => "xAI API key",
            (Provider::OpenRouter, _) => "OpenRouter key",
            (Provider::Custom, _) => "Custom endpoint",
        }
    }

    pub fn preset_endpoint(&self) -> Option<&'static str> {
        match self {
            Provider::Ollama => Some("http://127.0.0.1:11434/v1"),
            Provider::OpenAi => Some("https://api.openai.com/v1"),
            Provider::Anthropic => Some("https://api.anthropic.com/v1"),
            Provider::XAi => Some("https://api.x.ai/v1"),
            Provider::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Provider::Custom | Provider::Cli => None,
        }
    }

    /// Text leaves the machine: always for a command line agent, and for every
    /// HTTP provider whose endpoint host is not loopback (an Ollama pointed at
    /// another machine is remote too).
    pub fn is_remote(&self, endpoint: &str) -> bool {
        match self {
            Provider::Cli => true,
            _ => !is_loopback(endpoint),
        }
    }

    /// Bearer `Authorization` when a key is set (Anthropic uses its own header).
    pub fn bearer(&self) -> bool {
        !matches!(self, Provider::Anthropic)
    }
}

/// The host an endpoint URL really connects to, lower case, without scheme,
/// userinfo, port or brackets. `http://127.0.0.1:80@example.com/v1` is
/// `example.com`. Empty when there is none.
pub fn endpoint_host(endpoint: &str) -> String {
    let rest = endpoint.trim();
    let rest = rest.split_once("://").map(|(_, r)| r).unwrap_or(rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// True for `http://` to a host that is not this machine: key and transcript
/// would travel unencrypted.
pub fn is_clear_text(endpoint: &str) -> bool {
    endpoint.trim().to_ascii_lowercase().starts_with("http://") && !is_loopback(endpoint)
}

fn is_loopback(endpoint: &str) -> bool {
    let host = endpoint_host(endpoint);
    if host == "localhost" {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliPreset {
    Claude,
    Codex,
    Gemini,
}

impl CliPreset {
    pub const ALL: [CliPreset; 3] = [CliPreset::Claude, CliPreset::Codex, CliPreset::Gemini];

    pub fn parse(s: &str) -> Option<CliPreset> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "claude" => CliPreset::Claude,
            "codex" => CliPreset::Codex,
            "gemini" => CliPreset::Gemini,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            CliPreset::Claude => "claude",
            CliPreset::Codex => "codex",
            CliPreset::Gemini => "gemini",
        }
    }

    pub fn program(&self) -> &'static str {
        self.name()
    }

    pub fn command(&self) -> Vec<String> {
        let parts: &[&str] = match self {
            // No built-in tools, no MCP servers, no user/project settings (so
            // no allow rules, hooks or plugins), no skills: text in, text out.
            CliPreset::Claude => &[
                "claude",
                "-p",
                "--output-format",
                "text",
                "--tools",
                "",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--model",
                "{model}",
                "--",
                "{prompt}",
            ],
            // Codex has no tool-less mode: the read-only sandbox (no writes, no
            // network for commands) without the user's config, so no MCP servers.
            CliPreset::Codex => &[
                "codex",
                "exec",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "--ignore-user-config",
                "--ignore-rules",
                "--ephemeral",
                "-m",
                "{model}",
                "--",
                "{prompt}",
            ],
            // `{prompt}` is the value of `-p`, so it cannot be read as a flag.
            CliPreset::Gemini => &[
                "gemini",
                "-p",
                "{prompt}",
                "--approval-mode",
                "plan",
                "-m",
                "{model}",
            ],
        };
        parts.iter().map(|s| s.to_string()).collect()
    }
}

impl AiConfig {
    pub fn kind(&self) -> Provider {
        Provider::parse(&self.provider).unwrap_or(Provider::Custom)
    }

    pub fn cli_preset(&self) -> Option<CliPreset> {
        CliPreset::parse(&self.cli)
    }

    pub fn is_remote(&self) -> bool {
        self.kind().is_remote(&self.endpoint)
    }

    /// What a "send my transcripts there" consent covers: the provider plus
    /// the host (or the agent program). Consent given for one target does not
    /// carry over to another.
    pub fn consent_target(&self) -> String {
        match self.kind() {
            Provider::Cli => {
                let program = match self.command.first() {
                    Some(program) => program.as_str(),
                    None => self.cli.trim(),
                };
                format!("cli:{program}")
            }
            kind => format!("{}:{}", kind.name(), endpoint_host(&self.endpoint)),
        }
    }

    /// The label for the consent prompt: names the host for HTTP providers and
    /// says so when the connection is not encrypted.
    pub fn consent_label(&self) -> String {
        let label = self.kind().label(self.cli_preset());
        if self.kind() == Provider::Cli {
            return label.to_string();
        }
        let host = endpoint_host(&self.endpoint);
        if is_clear_text(&self.endpoint) {
            format!("{label} ({host}, not encrypted)")
        } else {
            format!("{label} ({host})")
        }
    }

    /// This config with another provider swapped in for one run. The model,
    /// endpoint and custom command go back to that provider's own, and the API
    /// key and the remote consent are dropped: both belong to the configured
    /// provider only.
    pub fn switched_to(&self, provider: Provider, cli: Option<CliPreset>) -> AiConfig {
        if provider == self.kind() && cli == self.cli_preset() {
            return self.clone();
        }
        AiConfig {
            provider: provider.name().to_string(),
            cli: cli.map(|c| c.name().to_string()).unwrap_or_default(),
            command: Vec::new(),
            model: String::new(),
            endpoint: provider
                .preset_endpoint()
                .map(str::to_string)
                .unwrap_or_default(),
            api_key: String::new(),
            confirmed_remote: false,
            auto: self.auto,
        }
    }

    /// `ollama`, `cli:claude`, `cli:claude:sonnet`, `openai:gpt-4o`, for the provenance line.
    pub fn describe(&self) -> String {
        let mut s = self.kind().name().to_string();
        if self.kind() == Provider::Cli && !self.cli.is_empty() {
            s.push(':');
            s.push_str(&self.cli);
        }
        if !self.model.trim().is_empty() {
            s.push(':');
            s.push_str(self.model.trim());
        }
        s
    }
}

/// The command to run for `provider = "cli"`, with `{prompt}` and `{model}` filled in.
pub fn cli_command(ai: &AiConfig, prompt: &str) -> Result<Vec<String>, CleanupError> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    cli_command_on_path(ai, prompt, &path)
}

/// `cli_command` with an explicit PATH, so tests do not depend on what is installed.
pub fn cli_command_on_path(
    ai: &AiConfig,
    prompt: &str,
    path_like: &std::ffi::OsStr,
) -> Result<Vec<String>, CleanupError> {
    let template = if !ai.command.is_empty() {
        ai.command.clone()
    } else {
        ai.cli_preset()
            .ok_or_else(|| CleanupError::Endpoint(format!("unknown cli preset \"{}\"", ai.cli)))?
            .command()
    };
    let model = ai.model.trim();
    let mut out: Vec<String> = Vec::with_capacity(template.len());
    for arg in &template {
        if arg == "{model}" {
            if model.is_empty() {
                // Drop the flag that introduced the model, e.g. `--model` or `-m`.
                if out.last().is_some_and(|last| last.starts_with('-')) {
                    out.pop();
                }
                continue;
            }
            out.push(model.to_string());
            continue;
        }
        // The model first: a `{model}` inside the user's instruction stays as written.
        out.push(arg.replace("{model}", model).replace("{prompt}", prompt));
    }
    let Some(program) = out.first() else {
        return Err(CleanupError::Endpoint("empty cli command".into()));
    };
    if !program.contains('/') && !crate::transcribe::executable_on_path(path_like, program) {
        return Err(CleanupError::Endpoint(format!(
            "{program} is not installed"
        )));
    }
    Ok(out)
}

pub fn run_cli_cleanup(
    ai: &AiConfig,
    instruction: &str,
    transcript: &str,
) -> Result<String, CleanupError> {
    run_cli_cleanup_with_timeout(ai, instruction, transcript, CLI_TIMEOUT)
}

/// Runs the agent with the transcript on stdin in an empty directory, without
/// `NOTATAKA_*` in its environment, and kills it at `timeout`.
pub fn run_cli_cleanup_with_timeout(
    ai: &AiConfig,
    instruction: &str,
    transcript: &str,
    timeout: Duration,
) -> Result<String, CleanupError> {
    let argv = cli_command(ai, instruction)?;
    let dir = tempfile::tempdir().map_err(|e| CleanupError::Endpoint(e.to_string()))?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("NOTATAKA_") {
            cmd.env_remove(k);
        }
    }
    // Own process group, so a timeout also takes down anything the agent spawned.
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| CleanupError::Endpoint(e.to_string()))?;
    let pid = child.id();
    // Feed stdin on its own thread: a command that never reads would otherwise
    // block us on a full pipe, outside the timeout.
    let mut stdin = child.stdin.take().expect("piped stdin");
    let payload = transcript.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(payload.as_bytes());
    });
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = out_tx.send(s);
    });
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        let _ = err_tx.send(s);
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                kill_group(pid);
                let _ = child.wait();
                return Err(CleanupError::Endpoint(format!(
                    "timed out after {} seconds",
                    timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(CleanupError::Endpoint(e.to_string())),
        }
    };
    // A grandchild holding the pipes open must not hang us either.
    let stdout = out_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    let stderr = err_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    kill_group(pid);
    if !status.success() {
        let trimmed = stderr.trim();
        let tail: String = trimmed
            .chars()
            .rev()
            .take(200)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if tail.is_empty() {
            return Err(CleanupError::Endpoint(format!(
                "exit code {}",
                status.code().unwrap_or(-1)
            )));
        }
        return Err(CleanupError::Endpoint(tail));
    }
    if stdout.trim().is_empty() {
        return Err(CleanupError::Endpoint("the agent printed nothing".into()));
    }
    Ok(stdout.trim().to_string())
}

pub fn provenance_line(describe: &str, now: chrono::DateTime<chrono::Local>) -> String {
    format!(
        "<!-- cleanup: {describe} {} -->",
        now.format("%Y-%m-%d %H:%M")
    )
}

/// Auto-cleanup runs headless, so a remote provider needs the one-time consent first.
pub fn auto_cleanup_allowed(
    auto: bool,
    transcript_applied: bool,
    remote: bool,
    confirmed_remote: bool,
) -> bool {
    auto && transcript_applied && (!remote || confirmed_remote)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsableProvider {
    pub provider: Provider,
    pub cli: Option<CliPreset>,
    pub label: &'static str,
}

/// The configured default first, then Ollama when it answers, each cli preset on
/// PATH, and the configured key preset. No duplicates.
pub fn usable_providers(
    ai: &AiConfig,
    path_like: &std::ffi::OsStr,
    ollama_up: bool,
) -> Vec<UsableProvider> {
    let mut out: Vec<UsableProvider> = Vec::new();
    let mut push = |provider: Provider, cli: Option<CliPreset>| {
        if !out.iter().any(|u| u.provider == provider && u.cli == cli) {
            out.push(UsableProvider {
                provider,
                cli,
                label: provider.label(cli),
            });
        }
    };
    let default_cli = if ai.kind() == Provider::Cli {
        ai.cli_preset()
    } else {
        None
    };
    push(ai.kind(), default_cli);
    if ollama_up {
        push(Provider::Ollama, None);
    }
    for preset in CliPreset::ALL {
        if crate::transcribe::executable_on_path(path_like, preset.program()) {
            push(Provider::Cli, Some(preset));
        }
    }
    if !ai.api_key.is_empty() {
        for p in [
            Provider::OpenAi,
            Provider::Anthropic,
            Provider::XAi,
            Provider::OpenRouter,
        ] {
            if ai.kind() == p {
                push(p, None);
            }
        }
    }
    out
}

/// A fixed short ramble, as the agent receives it, for the Test button and
/// `notataka cleanup --test`.
pub fn test_transcript() -> &'static str {
    "2026-01-01 00:00 \u{b7} 0:20\n\nOkay quick test of the cleanup provider. Two things to remember: buy milk on the way home, and call the dentist tomorrow morning to move the appointment. Also an idea: keep the meeting notes in one folder so they are easy to find later."
}

pub const PICKER_WINDOW: Duration = Duration::from_secs(2);

/// A second Ctrl+Shift+L inside the window opens the provider picker.
pub fn second_press_within(prev: Option<Instant>, now: Instant) -> bool {
    matches!(prev, Some(t) if now.duration_since(t) <= PICKER_WINDOW)
}

/// Quick loopback probe so the picker can list Ollama only when it answers.
pub fn ollama_reachable(endpoint: &str) -> bool {
    ureq::get(&crate::cleanup::models_url(endpoint))
        .timeout(Duration::from_millis(300))
        .call()
        .is_ok()
}

/// SIGKILL the agent's whole process group (its pgid is its pid: see `process_group(0)`).
fn kill_group(pid: u32) {
    // SAFETY: plain syscall with a pid we spawned; a stale pgid is a harmless ESRCH.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// One entry point for every provider.
pub fn complete(
    ai: &AiConfig,
    instruction: &str,
    transcript: &str,
) -> Result<String, CleanupError> {
    match ai.kind() {
        Provider::Cli => run_cli_cleanup(ai, instruction, transcript),
        _ => chat_completions(ai, instruction, transcript),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AiConfig;

    #[test]
    fn provider_names_round_trip() {
        for (s, p) in [
            ("ollama", Provider::Ollama),
            ("openai", Provider::OpenAi),
            ("anthropic", Provider::Anthropic),
            ("xai", Provider::XAi),
            ("openrouter", Provider::OpenRouter),
            ("custom", Provider::Custom),
            ("cli", Provider::Cli),
        ] {
            assert_eq!(Provider::parse(s), Some(p));
            assert_eq!(Provider::parse(&s.to_uppercase()), Some(p));
            assert_eq!(p.name(), s);
        }
        assert_eq!(Provider::parse("grok"), None);
    }

    #[test]
    fn preset_endpoints() {
        assert_eq!(
            Provider::Ollama.preset_endpoint(),
            Some("http://127.0.0.1:11434/v1")
        );
        assert_eq!(
            Provider::OpenAi.preset_endpoint(),
            Some("https://api.openai.com/v1")
        );
        assert_eq!(
            Provider::Anthropic.preset_endpoint(),
            Some("https://api.anthropic.com/v1")
        );
        assert_eq!(Provider::XAi.preset_endpoint(), Some("https://api.x.ai/v1"));
        assert_eq!(
            Provider::OpenRouter.preset_endpoint(),
            Some("https://openrouter.ai/api/v1")
        );
        assert_eq!(Provider::Custom.preset_endpoint(), None);
        assert_eq!(Provider::Cli.preset_endpoint(), None);
    }

    #[test]
    fn remote_means_not_loopback() {
        assert!(!Provider::Ollama.is_remote("http://127.0.0.1:11434/v1"));
        assert!(Provider::OpenAi.is_remote("https://api.openai.com/v1"));
        assert!(Provider::Cli.is_remote(""));
        assert!(!Provider::Custom.is_remote("http://localhost:8080/v1"));
        assert!(!Provider::Custom.is_remote("http://[::1]:8080/v1"));
        assert!(Provider::Custom.is_remote("https://llm.example.net/v1"));
    }

    #[test]
    fn labels() {
        assert_eq!(Provider::Ollama.label(None), "Local Ollama");
        assert_eq!(
            Provider::Cli.label(Some(CliPreset::Claude)),
            "Claude Code (subscription)"
        );
        assert_eq!(
            Provider::Cli.label(Some(CliPreset::Codex)),
            "Codex (ChatGPT subscription)"
        );
        assert_eq!(
            Provider::Cli.label(Some(CliPreset::Gemini)),
            "Gemini CLI (Google account)"
        );
        assert_eq!(Provider::OpenAi.label(None), "OpenAI API key");
        assert_eq!(Provider::Anthropic.label(None), "Anthropic API key");
        assert_eq!(Provider::XAi.label(None), "xAI API key");
        assert_eq!(Provider::OpenRouter.label(None), "OpenRouter key");
        assert_eq!(Provider::Custom.label(None), "Custom endpoint");
    }

    #[test]
    fn cli_presets() {
        assert_eq!(CliPreset::parse("Claude"), Some(CliPreset::Claude));
        assert_eq!(CliPreset::parse("nope"), None);
        for preset in CliPreset::ALL {
            let cmd = preset.command();
            assert_eq!(cmd[0], preset.program());
            assert!(cmd.contains(&"{prompt}".to_string()), "{cmd:?}");
            assert!(cmd.contains(&"{model}".to_string()), "{cmd:?}");
        }
    }

    fn follows(cmd: &[String], flag: &str, value: &str) -> bool {
        cmd.windows(2).any(|w| w[0] == flag && w[1] == value)
    }

    /// The transcript is untrusted text, so no preset may hand the agent
    /// tools, MCP servers or the user's own allow rules.
    #[test]
    fn cli_presets_run_the_agent_without_tools() {
        let claude = CliPreset::Claude.command();
        assert!(follows(&claude, "--tools", ""), "{claude:?}");
        assert!(follows(&claude, "--setting-sources", ""), "{claude:?}");
        assert!(claude.contains(&"--strict-mcp-config".to_string()));
        assert!(claude.contains(&"--disable-slash-commands".to_string()));

        let codex = CliPreset::Codex.command();
        assert!(follows(&codex, "--sandbox", "read-only"), "{codex:?}");
        assert!(codex.contains(&"--ignore-user-config".to_string()));

        let gemini = CliPreset::Gemini.command();
        assert!(follows(&gemini, "--approval-mode", "plan"), "{gemini:?}");
    }

    /// A prompt that starts with `-` must not be read as a flag: it is either
    /// behind `--` or the value of `-p`.
    #[test]
    fn cli_presets_keep_the_prompt_from_being_a_flag() {
        for preset in CliPreset::ALL {
            let cmd = preset.command();
            let at = cmd.iter().position(|a| a == "{prompt}").unwrap();
            assert!(
                cmd[at - 1] == "--" || cmd[at - 1] == "-p",
                "{preset:?}: {cmd:?}"
            );
            if cmd[at - 1] == "--" {
                assert_eq!(at, cmd.len() - 1, "{preset:?}: {cmd:?}");
            }
        }
    }

    #[test]
    fn cli_command_keeps_empty_arguments_and_drops_only_the_model_flag() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            dir.path().join("claude"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let ai = AiConfig {
            provider: "cli".into(),
            cli: "claude".into(),
            ..AiConfig::default()
        };
        let cmd = cli_command_on_path(&ai, "-x {model}", dir.path().as_os_str()).unwrap();
        assert!(follows(&cmd, "--tools", ""), "{cmd:?}");
        assert!(!cmd.contains(&"--model".to_string()), "{cmd:?}");
        // `{model}` inside the instruction is the user's text.
        assert_eq!(&cmd[cmd.len() - 2..], ["--", "-x {model}"]);
    }

    #[test]
    fn endpoint_host_is_the_host_that_is_connected_to() {
        for (endpoint, host) in [
            ("https://api.openai.com/v1", "api.openai.com"),
            ("http://127.0.0.1:11434/v1", "127.0.0.1"),
            ("http://[::1]:8080/v1", "::1"),
            ("http://127.0.0.1:80@example.com/v1", "example.com"),
            ("http://user:pw@Example.COM:8443/v1?x=1", "example.com"),
            ("http://localhost.:1/v1", "localhost"),
            ("example.net/v1", "example.net"),
            ("", ""),
        ] {
            assert_eq!(endpoint_host(endpoint), host, "{endpoint}");
        }
    }

    /// Remoteness comes from the host, for every HTTP provider.
    #[test]
    fn remote_is_judged_by_the_parsed_host() {
        assert!(Provider::Custom.is_remote("http://127.0.0.1:80@example.com/v1"));
        assert!(Provider::Ollama.is_remote("http://192.168.1.20:11434/v1"));
        assert!(!Provider::Ollama.is_remote("http://127.0.0.1:11434/v1"));
        assert!(!Provider::Custom.is_remote("http://127.8.9.1:1/v1"));
        assert!(!Provider::OpenAi.is_remote("http://localhost:4000/v1"));
        assert!(Provider::Custom.is_remote(""));
        assert!(Provider::Custom.is_remote("http://localhost.example.com/v1"));
    }

    #[test]
    fn consent_is_per_provider_and_host() {
        let openai = AiConfig {
            provider: "openai".into(),
            endpoint: "https://api.openai.com/v1".into(),
            ..AiConfig::default()
        };
        assert_eq!(openai.consent_target(), "openai:api.openai.com");
        assert_eq!(openai.consent_label(), "OpenAI API key (api.openai.com)");
        let custom = AiConfig {
            provider: "custom".into(),
            endpoint: "http://llm.example.net:8080/v1".into(),
            ..AiConfig::default()
        };
        assert_eq!(custom.consent_target(), "custom:llm.example.net");
        assert_eq!(
            custom.consent_label(),
            "Custom endpoint (llm.example.net, not encrypted)"
        );
        let claude = AiConfig {
            provider: "cli".into(),
            cli: "claude".into(),
            ..AiConfig::default()
        };
        assert_eq!(claude.consent_target(), "cli:claude");
        assert_eq!(claude.consent_label(), "Claude Code (subscription)");
        let own = cli_ai(&["/opt/agent", "{prompt}"]);
        assert_eq!(own.consent_target(), "cli:/opt/agent");
    }

    /// The key and the consent belong to the configured provider.
    #[test]
    fn switching_provider_drops_the_key_and_the_consent() {
        let ai = AiConfig {
            provider: "openai".into(),
            endpoint: "https://proxy.example.com/v1".into(),
            model: "gpt".into(),
            api_key: "sk-secret".into(),
            confirmed_remote: true,
            auto: true,
            ..AiConfig::default()
        };
        assert_eq!(ai.switched_to(Provider::OpenAi, None), ai);
        for (provider, cli) in [
            (Provider::XAi, None),
            (Provider::Ollama, None),
            (Provider::Cli, Some(CliPreset::Claude)),
        ] {
            let other = ai.switched_to(provider, cli);
            assert_eq!(other.kind(), provider);
            assert_eq!(other.api_key, "", "{provider:?}");
            assert!(!other.confirmed_remote, "{provider:?}");
            assert_eq!(other.model, "");
            assert_eq!(
                other.endpoint,
                provider.preset_endpoint().unwrap_or_default()
            );
            assert!(crate::cleanup::request_headers(&other)
                .iter()
                .all(|(_, v)| !v.contains("sk-secret")));
        }
    }

    #[test]
    fn ai_config_kind_and_describe() {
        let mut ai = AiConfig::default();
        assert_eq!(ai.kind(), Provider::Ollama);
        assert_eq!(ai.describe(), "ollama");
        ai.provider = "cli".into();
        ai.cli = "claude".into();
        ai.model = "sonnet".into();
        assert_eq!(ai.kind(), Provider::Cli);
        assert_eq!(ai.cli_preset(), Some(CliPreset::Claude));
        assert_eq!(ai.describe(), "cli:claude:sonnet");
        assert!(ai.is_remote());
    }

    fn cli_ai(command: &[&str]) -> AiConfig {
        AiConfig {
            provider: "cli".into(),
            command: command.iter().map(|s| s.to_string()).collect(),
            ..AiConfig::default()
        }
    }

    #[test]
    fn cli_command_substitutes_prompt_and_model() {
        let mut ai = cli_ai(&["sh", "-m", "{model}", "--sys={prompt}", "{prompt}"]);
        ai.model = "big".into();
        assert_eq!(
            cli_command(&ai, "DO IT").unwrap(),
            vec!["sh", "-m", "big", "--sys=DO IT", "DO IT"]
        );
        ai.model = String::new();
        assert_eq!(cli_command(&ai, "P").unwrap(), vec!["sh", "--sys=P", "P"]);
    }

    #[test]
    fn cli_command_uses_the_preset_when_command_is_empty() {
        let mut ai = AiConfig {
            provider: "cli".into(),
            cli: "gemini".into(),
            ..AiConfig::default()
        };
        ai.model = "flash".into();
        // A fake `gemini` on a private PATH: the runner need not have the real one.
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("gemini"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            dir.path().join("gemini"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let cmd = cli_command_on_path(&ai, "P", dir.path().as_os_str()).unwrap();
        assert_eq!(cmd[0], "gemini");
        assert!(cmd.contains(&"flash".to_string()));
        assert!(cmd.contains(&"P".to_string()));
        ai.cli = "nope".into();
        assert!(cli_command_on_path(&ai, "P", dir.path().as_os_str()).is_err());
    }

    #[test]
    fn cli_command_reports_a_missing_program() {
        let ai = cli_ai(&["definitely-not-installed-xyz", "{prompt}"]);
        let err = cli_command(&ai, "P").unwrap_err();
        assert_eq!(
            err.to_string(),
            "definitely-not-installed-xyz is not installed"
        );
    }

    #[test]
    fn run_cli_cleanup_feeds_stdin_and_returns_stdout() {
        // The fake reports the prompt's length rather than echoing it, because an
        // echoed prompt contains headings and the reply extractor would cut at them.
        let ai = cli_ai(&[
            "sh",
            "-c",
            "printf 'seen:'; cat; printf ' | %s' \"${#1}\"",
            "sh",
            "{prompt}",
        ]);
        let out = run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "hello transcript").unwrap();
        let expected = format!(
            "seen:hello transcript | {}",
            crate::DEFAULT_INSTRUCTION.chars().count()
        );
        assert_eq!(out, expected);
    }

    #[test]
    fn run_cli_cleanup_returns_the_reply_as_written() {
        let reply = "Sure! Here it is:\n```markdown\n# T\n```\n";
        let script = format!("cat >/dev/null; printf '%b' '{reply}'");
        let ai = cli_ai(&["sh", "-c", &script, "sh"]);
        let out = run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "x").unwrap();
        assert_eq!(out, "Sure! Here it is:\n```markdown\n# T\n```");
    }

    #[test]
    fn run_cli_cleanup_reports_exit_code_and_stderr() {
        let ai = cli_ai(&[
            "sh",
            "-c",
            "cat >/dev/null; echo 'not logged in' >&2; exit 3",
            "sh",
        ]);
        let err = run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "x").unwrap_err();
        assert!(err.to_string().contains("not logged in"), "{err}");
        let ai = cli_ai(&["sh", "-c", "cat >/dev/null; exit 4", "sh"]);
        assert_eq!(
            run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "x")
                .unwrap_err()
                .to_string(),
            "exit code 4"
        );
        let ai = cli_ai(&["sh", "-c", "cat >/dev/null", "sh"]);
        assert_eq!(
            run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "x")
                .unwrap_err()
                .to_string(),
            "the agent printed nothing"
        );
    }

    #[test]
    fn run_cli_cleanup_hands_the_instruction_to_the_agent() {
        let ai = cli_ai(&["sh", "-c", "printf %s \"$1\"", "sh", "{prompt}"]);
        assert_eq!(run_cli_cleanup(&ai, "Mine.", "x").unwrap(), "Mine.");
    }

    #[test]
    fn run_cli_cleanup_times_out() {
        let ai = cli_ai(&["sh", "-c", "cat >/dev/null; sleep 5", "sh"]);
        let started = std::time::Instant::now();
        let err = run_cli_cleanup_with_timeout(
            &ai,
            crate::DEFAULT_INSTRUCTION,
            "x",
            std::time::Duration::from_secs(1),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "timed out after 1 seconds");
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn run_cli_cleanup_runs_in_an_empty_dir_without_notataka_env() {
        std::env::set_var("NOTATAKA_TEST_LEAK", "1");
        let ai = cli_ai(&[
            "sh",
            "-c",
            "cat >/dev/null; printf '%s[%s]' \"$(ls -A | wc -l | tr -d ' ')\" \"$NOTATAKA_TEST_LEAK\"",
            "sh",
        ]);
        let out = run_cli_cleanup(&ai, crate::DEFAULT_INSTRUCTION, "x").unwrap();
        std::env::remove_var("NOTATAKA_TEST_LEAK");
        assert_eq!(out.trim(), "0[]");
    }

    #[test]
    fn provenance_line_format() {
        use chrono::TimeZone;
        let now = chrono::Local
            .with_ymd_and_hms(2026, 9, 27, 14, 30, 0)
            .unwrap();
        assert_eq!(
            provenance_line("cli:claude:sonnet", now),
            "<!-- cleanup: cli:claude:sonnet 2026-09-27 14:30 -->"
        );
    }

    #[test]
    fn usable_providers_lists_default_first_then_installed_and_keyed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            dir.path().join("claude"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let ai = AiConfig {
            provider: "openai".into(),
            api_key: "k".into(),
            ..AiConfig::default()
        };
        let list = usable_providers(&ai, dir.path().as_os_str(), true);
        let names: Vec<String> = list
            .iter()
            .map(|u| match u.cli {
                Some(c) => format!("cli:{}", c.name()),
                None => u.provider.name().to_string(),
            })
            .collect();
        assert_eq!(names, vec!["openai", "ollama", "cli:claude"]);
        let list = usable_providers(&ai, dir.path().as_os_str(), false);
        assert!(!list.iter().any(|u| u.provider == Provider::Ollama));
    }

    #[test]
    fn auto_cleanup_needs_confirmation_for_remote() {
        assert!(auto_cleanup_allowed(true, true, false, false));
        assert!(!auto_cleanup_allowed(true, true, true, false));
        assert!(auto_cleanup_allowed(true, true, true, true));
        assert!(!auto_cleanup_allowed(false, true, false, true));
        assert!(!auto_cleanup_allowed(true, false, false, true));
    }

    #[test]
    fn test_transcript_is_model_input() {
        assert!(test_transcript().starts_with("2026-01-01 00:00 \u{b7} 0:20\n\n"));
    }

    #[test]
    fn second_shortcut_press_within_two_seconds_opens_the_picker() {
        let now = std::time::Instant::now();
        assert!(second_press_within(
            Some(now - std::time::Duration::from_secs(1)),
            now
        ));
        assert!(!second_press_within(
            Some(now - std::time::Duration::from_secs(3)),
            now
        ));
        assert!(!second_press_within(None, now));
    }

    #[test]
    fn run_cli_cleanup_does_not_hang_on_a_command_that_never_reads_stdin() {
        let big = "x".repeat(300_000);
        let ai = cli_ai(&[
            "sh",
            "-c",
            "sleep 0.3; printf '# T\\n\\n## Summary\\n'",
            "sh",
        ]);
        let started = std::time::Instant::now();
        let out = run_cli_cleanup_with_timeout(
            &ai,
            crate::DEFAULT_INSTRUCTION,
            &big,
            std::time::Duration::from_secs(5),
        )
        .unwrap();
        assert!(out.starts_with("# T"));
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn run_cli_cleanup_kills_the_whole_process_group_on_timeout() {
        let marker = format!("/tmp/notataka-pg-{}", std::process::id());
        let _ = std::fs::remove_file(&marker);
        let script = format!("cat >/dev/null; (sleep 3; touch {marker}) & sleep 10");
        let ai = cli_ai(&["sh", "-c", &script, "sh"]);
        let err = run_cli_cleanup_with_timeout(
            &ai,
            crate::DEFAULT_INSTRUCTION,
            "x",
            std::time::Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("timed out"));
        std::thread::sleep(std::time::Duration::from_millis(3600));
        assert!(
            !std::path::Path::new(&marker).exists(),
            "grandchild survived the timeout"
        );
    }

    #[test]
    fn complete_dispatches_by_provider() {
        let ai = cli_ai(&["sh", "-c", "cat >/dev/null; printf 'via cli'", "sh"]);
        assert_eq!(
            complete(&ai, crate::DEFAULT_INSTRUCTION, "x").unwrap(),
            "via cli"
        );
        let http = AiConfig {
            endpoint: "http://127.0.0.1:1/v1".into(),
            model: "m".into(),
            ..AiConfig::default()
        };
        assert!(complete(&http, crate::DEFAULT_INSTRUCTION, "x").is_err());
    }
}
