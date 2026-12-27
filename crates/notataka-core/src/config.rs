use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::paths::{default_vault_path, expand_tilde};
use crate::theme::{ThemeBase, ThemeConfig};

#[derive(Deserialize, Default)]
struct ConfigFile {
    vault: Option<String>,
    ai: Option<AiFile>,
    theme: Option<ThemeFile>,
    editor: Option<EditorFile>,
    ramble: Option<RambleFile>,
    inbox: Option<InboxFile>,
}

#[derive(Deserialize, Default)]
struct InboxFile {
    dir: Option<String>,
}

pub const DEFAULT_INBOX_DIR: &str = "Inbox";

/// `[inbox]`: the vault folder phones drop files into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxConfig {
    pub dir: String,
}

impl Default for InboxConfig {
    fn default() -> Self {
        Self {
            dir: DEFAULT_INBOX_DIR.to_string(),
        }
    }
}

impl InboxConfig {
    fn from_file(file: Option<InboxFile>) -> Self {
        let Some(dir) = file.and_then(|f| f.dir) else {
            return Self::default();
        };
        match crate::folders::validate_folder_name(&dir) {
            Ok(dir) => Self { dir },
            Err(_) => {
                eprintln!(
                    "notataka: [inbox] dir {dir:?} is not a plain folder name; using \"Inbox\""
                );
                Self::default()
            }
        }
    }
}

#[derive(Deserialize, Default)]
struct EditorFile {
    max_width: Option<i32>,
}

#[derive(Deserialize, Default)]
struct RambleFile {
    inhibit_idle: Option<bool>,
    unmute_mic: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorConfig {
    /// Widest text column in pixels; the note is centred inside the pane.
    pub max_width: i32,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            max_width: crate::style::EDITOR_MAX_WIDTH,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RambleConfig {
    /// Hold an idle inhibitor while recording so the screen does not lock mid-take.
    pub inhibit_idle: bool,
    /// Unmute a muted default microphone for the take and mute it again after.
    /// The unmute is system-wide, so other apps hear the mic meanwhile; false
    /// makes a ramble on a muted mic stop with a message instead.
    pub unmute_mic: bool,
}

impl Default for RambleConfig {
    fn default() -> Self {
        Self {
            inhibit_idle: true,
            unmute_mic: true,
        }
    }
}

#[derive(Deserialize, Default)]
struct ThemeFile {
    base: Option<String>,
    colors: Option<BTreeMap<String, String>>,
}

impl ThemeFile {
    fn into_config(self) -> ThemeConfig {
        let base = match self.base.as_deref() {
            None => ThemeBase::default(),
            Some(name) => ThemeBase::parse(name).unwrap_or_else(|| {
                eprintln!("notataka: unknown [theme] base {name:?}; using \"system\"");
                ThemeBase::default()
            }),
        };
        ThemeConfig {
            base,
            colors: self.colors.unwrap_or_default(),
        }
    }
}

#[derive(Deserialize, Default)]
struct AiFile {
    endpoint: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    auto: Option<bool>,
    provider: Option<String>,
    cli: Option<String>,
    command: Option<Vec<String>>,
    confirmed_remote: Option<bool>,
    /// The `consent_target()` the consent was given for.
    confirmed_for: Option<String>,
}

pub const DEFAULT_AI_ENDPOINT: &str = "http://127.0.0.1:11434/v1";
/// Empty means: ask the endpoint for its models and pick one (`resolve_model`).
pub const DEFAULT_AI_MODEL: &str = "";
pub const ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com/v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiConfig {
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
    pub auto: bool,
    /// One of the `Provider` names; kept as a string for old configs.
    pub provider: String,
    /// `claude` | `codex` | `gemini`, for `provider = "cli"`.
    pub cli: String,
    /// Overrides the cli preset's command when non-empty.
    pub command: Vec<String>,
    /// The user said "don't ask again" for exactly this provider and host
    /// (`consent_target()`); a config that points elsewhere reads as false.
    pub confirmed_remote: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_AI_ENDPOINT.to_string(),
            model: DEFAULT_AI_MODEL.to_string(),
            api_key: String::new(),
            auto: false,
            provider: "ollama".to_string(),
            cli: String::new(),
            command: Vec::new(),
            confirmed_remote: false,
        }
    }
}

impl AiConfig {
    fn from_file(file: Option<AiFile>) -> Self {
        use crate::provider::Provider;
        let file = file.unwrap_or_default();
        let explicit_endpoint = file.endpoint.filter(|e| !e.trim().is_empty());
        let provider = match file.provider.as_deref().and_then(Provider::parse) {
            Some(p) => p,
            None => match &explicit_endpoint {
                Some(e) if e != DEFAULT_AI_ENDPOINT => Provider::Custom,
                _ => Provider::Ollama,
            },
        };
        let endpoint = explicit_endpoint
            .or_else(|| provider.preset_endpoint().map(str::to_string))
            .unwrap_or_default();
        let mut ai = Self {
            endpoint,
            model: file.model.unwrap_or_else(|| DEFAULT_AI_MODEL.to_string()),
            api_key: file.api_key.unwrap_or_default(),
            auto: file.auto.unwrap_or(false),
            provider: provider.name().to_string(),
            cli: file.cli.unwrap_or_default(),
            command: file.command.unwrap_or_default(),
            confirmed_remote: false,
        };
        // Consent is for one provider and host. A flag without its target (an
        // older config) or for another target does not count: ask again.
        ai.confirmed_remote = file.confirmed_remote.unwrap_or(false)
            && file.confirmed_for.as_deref() == Some(ai.consent_target().as_str());
        ai
    }
}

pub struct Config {
    pub vault: PathBuf,
    pub ai: AiConfig,
    pub theme: ThemeConfig,
    pub editor: EditorConfig,
    pub ramble: RambleConfig,
    pub inbox: InboxConfig,
    /// What was wrong in the file, one line each; the settings named there
    /// are at their defaults. Empty for a clean or missing file.
    pub problems: Vec<String>,
}

impl Config {
    pub fn load() -> Self {
        let path = crate::paths::config_path();
        let config = Self::load_from(&path);
        // The file is re-read many times in a session; say it once.
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            for problem in &config.problems {
                eprintln!("notataka: {}: {problem}", path.display());
            }
        });
        config
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut problems = Vec::new();
        let parsed = parse_config(&raw, &mut problems);
        let vault = parsed
            .vault
            .map(|v| expand_tilde(&v))
            .unwrap_or_else(default_vault_path);
        let holds_key = parsed
            .ai
            .as_ref()
            .and_then(|ai| ai.api_key.as_deref())
            .is_some_and(|key| !key.is_empty());
        if holds_key {
            tighten_key_file(path);
        }
        Self {
            vault,
            ai: AiConfig::from_file(parsed.ai),
            theme: parsed.theme.unwrap_or_default().into_config(),
            editor: EditorConfig {
                max_width: parsed
                    .editor
                    .and_then(|e| e.max_width)
                    .filter(|w| *w > 0)
                    .unwrap_or(crate::style::EDITOR_MAX_WIDTH),
            },
            ramble: {
                let file = parsed.ramble.unwrap_or_default();
                RambleConfig {
                    inhibit_idle: file.inhibit_idle.unwrap_or(true),
                    unmute_mic: file.unmute_mic.unwrap_or(true),
                }
            },
            inbox: InboxConfig::from_file(parsed.inbox),
            problems,
        }
    }
}

/// Reads the file one setting at a time, so a bad value costs only itself
/// A string where a number belongs under `[editor]` must not send
/// the vault back to `~/Notes`. Each problem is described in `problems`.
fn parse_config(raw: &str, problems: &mut Vec<String>) -> ConfigFile {
    let table: toml::Table = match raw.parse() {
        Ok(table) => table,
        Err(err) => {
            // Not TOML at all. The vault line is still looked for: with the
            // wrong vault, new notes and imports go to the wrong place.
            problems.push(format!(
                "not valid TOML, so every setting but the vault is at its default ({})",
                first_line(&err.to_string())
            ));
            return ConfigFile {
                vault: salvage_vault(raw),
                ..ConfigFile::default()
            };
        }
    };
    let vault = match table.get("vault") {
        None => None,
        Some(toml::Value::String(v)) => Some(v.clone()),
        Some(other) => {
            problems.push(format!(
                "vault must be a path in quotes, not {}; using the default vault",
                other.type_str()
            ));
            None
        }
    };
    ConfigFile {
        vault,
        ai: section(&table, "ai", problems),
        theme: section(&table, "theme", problems),
        editor: section(&table, "editor", problems),
        ramble: section(&table, "ramble", problems),
        inbox: section(&table, "inbox", problems),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

/// The `vault = "…"` line of a file that does not parse as a whole.
fn salvage_vault(raw: &str) -> Option<String> {
    raw.lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter(|line| line.trim_start().starts_with("vault"))
        .find_map(|line| {
            let table: toml::Table = line.parse().ok()?;
            table.get("vault")?.as_str().map(str::to_string)
        })
}

/// One `[name]` table. When it does not fit as a whole, the keys that are
/// fine on their own are kept and each bad one is reported and skipped.
fn section<T: serde::de::DeserializeOwned>(
    table: &toml::Table,
    name: &str,
    problems: &mut Vec<String>,
) -> Option<T> {
    let value = table.get(name)?;
    if let Ok(parsed) = value.clone().try_into::<T>() {
        return Some(parsed);
    }
    let Some(keys) = value.as_table() else {
        problems.push(format!("[{name}] must be a table; ignored"));
        return None;
    };
    let mut good = toml::Table::new();
    for (key, item) in keys {
        let mut one = toml::Table::new();
        one.insert(key.clone(), item.clone());
        match toml::Value::Table(one).try_into::<T>() {
            Ok(_) => {
                good.insert(key.clone(), item.clone());
            }
            Err(err) => problems.push(format!(
                "[{name}] {key} is ignored: {}",
                first_line(&err.to_string())
            )),
        }
    }
    toml::Value::Table(good).try_into::<T>().ok()
}

/// A hand-made config with an API key is often 0644. Notataka writes it 0600
/// itself, so do the same for one it only reads.
fn tighten_key_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 == 0 {
        return;
    }
    match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        Ok(()) => eprintln!(
            "notataka: {} holds an API key and was readable by others (mode {mode:o}); now 600",
            path.display()
        ),
        Err(err) => eprintln!(
            "notataka: {} holds an API key and is readable by others (mode {mode:o}): {err}",
            path.display()
        ),
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            vault: default_vault_path(),
            ai: AiConfig::default(),
            theme: ThemeConfig::default(),
            editor: EditorConfig::default(),
            ramble: RambleConfig::default(),
            inbox: InboxConfig::default(),
            problems: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One bad value costs only itself.
    #[test]
    fn a_bad_value_does_not_reset_the_vault_or_the_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "vault = \"/data/MyVault\"\n\n[editor]\nmax_width = \"720\"\n\n[ai]\nprovider = \"openai\"\nauto = \"yes\"\nmodel = \"gpt\"\n\n[ramble]\ninhibit_idle = false\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.vault, PathBuf::from("/data/MyVault"));
        assert_eq!(cfg.editor.max_width, crate::style::EDITOR_MAX_WIDTH);
        assert_eq!(cfg.ai.provider, "openai");
        assert_eq!(cfg.ai.model, "gpt");
        assert!(!cfg.ai.auto);
        assert!(!cfg.ramble.inhibit_idle);
        assert_eq!(cfg.problems.len(), 2, "{:?}", cfg.problems);
        assert!(cfg
            .problems
            .iter()
            .any(|p| p.starts_with("[editor] max_width")));
        assert!(cfg.problems.iter().any(|p| p.starts_with("[ai] auto")));
    }

    #[test]
    fn a_file_that_is_not_toml_still_keeps_its_vault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "vault = \"/data/MyVault\"\n\n[ai\nprovider = \"openai\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.vault, PathBuf::from("/data/MyVault"));
        assert_eq!(cfg.ai, AiConfig::default());
        assert_eq!(cfg.problems.len(), 1);
        assert!(
            cfg.problems[0].contains("not valid TOML"),
            "{:?}",
            cfg.problems
        );
    }

    #[test]
    fn a_clean_or_missing_config_has_no_problems() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        assert!(Config::load_from(&path).problems.is_empty());
        std::fs::write(&path, "vault = \"~/Vault\"\n[ai]\nfuture_key = 1\n").unwrap();
        assert!(Config::load_from(&path).problems.is_empty());
        std::fs::write(&path, "vault = 3\n").unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.vault, default_vault_path());
        assert_eq!(cfg.problems.len(), 1);
    }

    #[test]
    fn a_config_with_a_key_is_made_private_and_one_without_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let keyed = dir.path().join("keyed.toml");
        std::fs::write(&keyed, "[ai]\nprovider = \"openai\"\napi_key = \"sk-x\"\n").unwrap();
        std::fs::set_permissions(&keyed, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(Config::load_from(&keyed).ai.api_key, "sk-x");
        assert_eq!(mode(&keyed), 0o600);

        let plain = dir.path().join("plain.toml");
        std::fs::write(&plain, "vault = \"~/Vault\"\n[ai]\napi_key = \"\"\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        Config::load_from(&plain);
        assert_eq!(mode(&plain), 0o644);
    }

    #[test]
    fn missing_theme_table_follows_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "vault = \"~/Vault\"\n").unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.theme, ThemeConfig::default());
        assert_eq!(cfg.theme.base, ThemeBase::System);
    }

    #[test]
    fn theme_base_and_colors_parse() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[theme]\nbase = \"Paper\"\n\n[theme.colors]\naccent = \"#c2691c\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.theme.base, ThemeBase::Paper);
        assert_eq!(
            cfg.theme.colors.get("accent").map(String::as_str),
            Some("#c2691c")
        );
    }

    #[test]
    fn editor_and_ramble_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "vault = \"~/Vault\"\n").unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.editor.max_width, crate::style::EDITOR_MAX_WIDTH);
        assert!(cfg.ramble.inhibit_idle);
    }

    #[test]
    fn editor_and_ramble_tables_parse() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[editor]\nmax_width = 640\n\n[ramble]\ninhibit_idle = false\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.editor.max_width, 640);
        assert!(!cfg.ramble.inhibit_idle);
        assert!(cfg.ramble.unmute_mic);
        std::fs::write(&path, "[ramble]\nunmute_mic = false\n").unwrap();
        let cfg = Config::load_from(&path);
        assert!(!cfg.ramble.unmute_mic);
        assert!(cfg.ramble.inhibit_idle);
    }

    #[test]
    fn unknown_theme_base_falls_back_to_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "[theme]\nbase = \"neon\"\n").unwrap();
        assert_eq!(Config::load_from(&path).theme.base, ThemeBase::System);
    }

    #[test]
    fn missing_model_means_ask_the_endpoint() {
        let cfg = Config::load_from(Path::new("/nonexistent/notataka.toml"));
        assert_eq!(cfg.ai.model, "");
    }

    #[test]
    fn explicit_model_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[ai]\nmodel = \"qwen3:8b\"\n").unwrap();
        assert_eq!(Config::load_from(&path).ai.model, "qwen3:8b");
    }

    #[test]
    fn missing_file_defaults_to_home_notes() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("nope.toml"));
        assert!(cfg.vault.ends_with("Notes"));
    }

    #[test]
    fn tilde_and_custom_vault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "vault = \"~/Vault\"\n").unwrap();
        let cfg = Config::load_from(&path);
        assert!(cfg.vault.ends_with("Vault"));
        assert!(cfg.vault.is_absolute());
    }

    #[test]
    fn missing_file_ai_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("nope.toml"));
        assert_eq!(cfg.ai.endpoint, DEFAULT_AI_ENDPOINT);
        assert_eq!(cfg.ai.model, DEFAULT_AI_MODEL);
        assert_eq!(cfg.ai.api_key, "");
        assert!(!cfg.ai.auto);
        assert_eq!(cfg.ai.provider, "ollama");
    }

    #[test]
    fn ai_table_omits_auto_and_defaults_false() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[ai]\nendpoint = \"http://127.0.0.1:4000/v1\"\nmodel = \"qwen2.5\"\napi_key = \"sk-test\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.endpoint, "http://127.0.0.1:4000/v1");
        assert_eq!(cfg.ai.model, "qwen2.5");
        assert_eq!(cfg.ai.api_key, "sk-test");
        assert!(!cfg.ai.auto);
    }

    #[test]
    fn ai_auto_false_when_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "[ai]\nauto = false\n").unwrap();
        let cfg = Config::load_from(&path);
        assert!(!cfg.ai.auto);
    }

    #[test]
    fn ai_auto_true_when_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "[ai]\nauto = true\n").unwrap();
        let cfg = Config::load_from(&path);
        assert!(cfg.ai.auto);
        assert_eq!(cfg.ai.endpoint, DEFAULT_AI_ENDPOINT);
    }

    #[test]
    fn anthropic_provider_preset_fills_base_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[ai]\nprovider = \"anthropic\"\napi_key = \"sk-ant\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.provider, "anthropic");
        assert_eq!(cfg.ai.endpoint, ANTHROPIC_ENDPOINT);
        assert_eq!(cfg.ai.api_key, "sk-ant");
    }

    #[test]
    fn anthropic_provider_keeps_explicit_endpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[ai]\nprovider = \"anthropic\"\nendpoint = \"http://127.0.0.1:8080/v1\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.endpoint, "http://127.0.0.1:8080/v1");
    }

    #[test]
    fn old_config_without_provider_is_ollama_or_custom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "[ai]\nmodel = \"qwen3:8b\"\n").unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.provider, "ollama");
        assert_eq!(cfg.ai.endpoint, DEFAULT_AI_ENDPOINT);
        std::fs::write(
            &path,
            "[ai]\nendpoint = \"https://llm.example.net/v1\"\napi_key = \"k\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.provider, "custom");
        assert_eq!(cfg.ai.endpoint, "https://llm.example.net/v1");
    }

    #[test]
    fn presets_fill_endpoint_unless_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(&path, "[ai]\nprovider = \"xai\"\napi_key = \"k\"\n").unwrap();
        assert_eq!(Config::load_from(&path).ai.endpoint, "https://api.x.ai/v1");
        std::fs::write(
            &path,
            "[ai]\nprovider = \"openrouter\"\nendpoint = \"http://127.0.0.1:9/v1\"\n",
        )
        .unwrap();
        assert_eq!(
            Config::load_from(&path).ai.endpoint,
            "http://127.0.0.1:9/v1"
        );
    }

    #[test]
    fn cli_fields_and_confirmed_remote() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.toml");
        std::fs::write(
            &path,
            "[ai]\nprovider = \"cli\"\ncli = \"codex\"\ncommand = [\"codex\", \"exec\", \"{prompt}\"]\nconfirmed_remote = true\nconfirmed_for = \"cli:codex\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.ai.cli, "codex");
        assert_eq!(cfg.ai.command, vec!["codex", "exec", "{prompt}"]);
        assert!(cfg.ai.confirmed_remote);
        // A bare flag from before consent was per target asks again.
        std::fs::write(
            &path,
            "[ai]\nprovider = \"openai\"\nconfirmed_remote = true\n",
        )
        .unwrap();
        assert!(!Config::load_from(&path).ai.confirmed_remote);
        assert_eq!(cfg.ai.endpoint, "");
        let d = AiConfig::default();
        assert!(!d.confirmed_remote);
        assert!(d.command.is_empty());
    }

    #[test]
    fn inbox_dir_defaults_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        assert_eq!(Config::load_from(&path).inbox.dir, "Inbox");
        std::fs::write(&path, "[inbox]\ndir = \"Phone\"\n").unwrap();
        assert_eq!(Config::load_from(&path).inbox.dir, "Phone");
        std::fs::write(&path, "[inbox]\ndir = \"a/b\"\n").unwrap();
        assert_eq!(
            Config::load_from(&path).inbox.dir,
            "Inbox",
            "invalid names fall back"
        );
    }
}
