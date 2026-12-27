//! Round-trip writer for `~/.config/notataka/config.toml`: edits only the keys it is
//! given, keeps comments and unknown keys, writes with mode 0600.

use std::io;
use std::path::Path;

use toml_edit::{value, DocumentMut, Item, Table};

use crate::config::AiConfig;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AiSettings {
    pub provider: String,
    pub cli: String,
    pub model: String,
    pub endpoint: String,
    pub api_key: String,
    pub auto: bool,
    pub confirmed_remote: bool,
}

impl From<&AiConfig> for AiSettings {
    fn from(ai: &AiConfig) -> Self {
        Self {
            provider: ai.provider.clone(),
            cli: ai.cli.clone(),
            model: ai.model.clone(),
            endpoint: ai.endpoint.clone(),
            api_key: ai.api_key.clone(),
            auto: ai.auto,
            confirmed_remote: ai.confirmed_remote,
        }
    }
}

/// Writes the `[ai]` settings (and the vault when given) into the config file,
/// keeping everything else in it. `command` is never written here.
pub fn write_ai_settings(path: &Path, vault: Option<&str>, ai: &AiSettings) -> io::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: DocumentMut = existing
        .parse()
        .map_err(|e: toml_edit::TomlError| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if let Some(v) = vault {
        doc["vault"] = value(v);
    }
    if doc.get("ai").is_none() {
        doc["ai"] = Item::Table(Table::new());
    }
    let ai_table = doc["ai"]
        .as_table_like_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "[ai] is not a table"))?;
    // A preset's own URL is not an override: write it empty so a later provider
    // change in the file is not pinned to a stale endpoint.
    let preset = crate::provider::Provider::parse(&ai.provider)
        .and_then(|p| p.preset_endpoint())
        .unwrap_or("");
    let endpoint = if ai.endpoint == preset {
        ""
    } else {
        ai.endpoint.as_str()
    };
    ai_table.insert("provider", value(&ai.provider));
    ai_table.insert("cli", value(&ai.cli));
    ai_table.insert("model", value(&ai.model));
    ai_table.insert("endpoint", value(endpoint));
    ai_table.insert("api_key", value(&ai.api_key));
    ai_table.insert("auto", value(ai.auto));
    ai_table.insert("confirmed_remote", value(ai.confirmed_remote));
    if ai.confirmed_remote {
        let target = consent_target_of(ai, &*ai_table);
        ai_table.insert("confirmed_for", value(target));
    } else {
        ai_table.remove("confirmed_for");
    }
    write_doc(path, &doc)
}

/// The consent target of the settings being written; a custom `command` already
/// in the file (never written here) is part of it.
fn consent_target_of(ai: &AiSettings, table: &dyn toml_edit::TableLike) -> String {
    let command = table
        .get("command")
        .and_then(|c| c.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let endpoint = if ai.endpoint.is_empty() {
        crate::provider::Provider::parse(&ai.provider)
            .and_then(|p| p.preset_endpoint())
            .unwrap_or("")
            .to_string()
    } else {
        ai.endpoint.clone()
    };
    AiConfig {
        provider: ai.provider.clone(),
        cli: ai.cli.clone(),
        endpoint,
        command,
        ..AiConfig::default()
    }
    .consent_target()
}

/// "Don't ask again": sets only `confirmed_remote = true` and the target it
/// was given for, touching nothing else.
pub fn write_confirmed_remote(path: &Path, target: &str) -> io::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: DocumentMut = existing
        .parse()
        .map_err(|e: toml_edit::TomlError| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if doc.get("ai").is_none() {
        doc["ai"] = Item::Table(Table::new());
    }
    doc["ai"]
        .as_table_like_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "[ai] is not a table"))?
        .insert("confirmed_remote", value(true));
    doc["ai"]
        .as_table_like_mut()
        .expect("checked above")
        .insert("confirmed_for", value(target));
    write_doc(path, &doc)
}

/// Mode 0600, through the one atomic writer: a unique temp name, and a
/// symlinked `config.toml` (stowed dotfiles) stays a symlink.
fn write_doc(path: &Path, doc: &DocumentMut) -> io::Result<()> {
    crate::vault::write_private(path, &doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn settings() -> AiSettings {
        AiSettings {
            provider: "cli".into(),
            cli: "claude".into(),
            model: "sonnet".into(),
            endpoint: String::new(),
            api_key: String::new(),
            auto: true,
            confirmed_remote: true,
        }
    }

    #[test]
    fn writes_a_fresh_file_with_mode_0600() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("notataka").join("config.toml");
        write_ai_settings(&p, Some("~/Notes"), &settings()).unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let cfg = crate::Config::load_from(&p);
        assert_eq!(cfg.ai.provider, "cli");
        assert_eq!(cfg.ai.cli, "claude");
        assert_eq!(cfg.ai.model, "sonnet");
        assert!(cfg.ai.auto);
        assert!(cfg.ai.confirmed_remote);
        assert!(cfg.vault.ends_with("Notes"));
    }

    #[test]
    fn keeps_comments_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(
            &p,
            "# my config\nvault = \"/tmp/v\"\nfuture_key = 1\n\n[ai]\n# local\nmodel = \"old\"\nextra = \"keep\"\n",
        )
        .unwrap();
        write_ai_settings(&p, None, &settings()).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("# my config"));
        assert!(text.contains("future_key = 1"));
        assert!(text.contains("extra = \"keep\""));
        assert!(text.contains("model = \"sonnet\""));
        assert!(text.contains("vault = \"/tmp/v\""));
        assert!(!text.contains("model = \"old\""));
    }

    #[test]
    fn empty_endpoint_and_key_are_written_as_empty_strings() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        write_ai_settings(&p, None, &settings()).unwrap();
        let cfg = crate::Config::load_from(&p);
        assert_eq!(cfg.ai.api_key, "");
        assert_eq!(cfg.ai.endpoint, "");
    }

    #[test]
    fn preset_endpoint_is_written_as_empty_and_an_override_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let mut s = settings();
        s.provider = "openai".into();
        s.endpoint = "https://api.openai.com/v1".into();
        write_ai_settings(&p, None, &s).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("endpoint = \"\""), "{text}");
        s.endpoint = "http://127.0.0.1:8080/v1".into();
        write_ai_settings(&p, None, &s).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            text.contains("endpoint = \"http://127.0.0.1:8080/v1\""),
            "{text}"
        );
    }

    #[test]
    fn write_confirmed_remote_touches_only_that_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "[ai]\nprovider = \"openai\"\napi_key = \"k\"\n# note\n").unwrap();
        write_confirmed_remote(&p, "openai:api.openai.com").unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("confirmed_remote = true"));
        assert!(text.contains("confirmed_for = \"openai:api.openai.com\""));
        assert!(crate::Config::load_from(&p).ai.confirmed_remote);
        assert!(text.contains("provider = \"openai\""));
        assert!(text.contains("# note"));
        assert!(!text.contains("endpoint"));
        let mode = std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(&p).unwrap()) & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// Consent written for one provider does not cover the next one.
    #[test]
    fn consent_does_not_survive_a_provider_or_host_change() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        write_ai_settings(&p, None, &settings()).unwrap();
        assert!(crate::Config::load_from(&p).ai.confirmed_remote);

        // Edited by hand to another provider: the old consent no longer counts.
        let text = std::fs::read_to_string(&p)
            .unwrap()
            .replace("provider = \"cli\"", "provider = \"custom\"")
            .replace(
                "endpoint = \"\"",
                "endpoint = \"https://llm.example.net/v1\"",
            );
        std::fs::write(&p, text).unwrap();
        let cfg = crate::Config::load_from(&p);
        assert_eq!(cfg.ai.provider, "custom");
        assert!(!cfg.ai.confirmed_remote);

        // Saved without consent: the stale target goes too.
        let mut s = settings();
        s.confirmed_remote = false;
        write_ai_settings(&p, None, &s).unwrap();
        assert!(!std::fs::read_to_string(&p)
            .unwrap()
            .contains("confirmed_for"));
    }

    #[test]
    fn consent_target_includes_a_custom_command_already_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "[ai]\ncommand = [\"/opt/agent\", \"{prompt}\"]\n").unwrap();
        write_ai_settings(&p, None, &settings()).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            text.contains("confirmed_for = \"cli:/opt/agent\""),
            "{text}"
        );
        assert!(crate::Config::load_from(&p).ai.confirmed_remote);
    }

    #[test]
    fn a_symlinked_config_stays_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles").join("config.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "# stowed\n").unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_ai_settings(&link, None, &settings()).unwrap();
        assert!(link.is_symlink());
        let text = std::fs::read_to_string(&real).unwrap();
        assert!(text.contains("# stowed") && text.contains("provider = \"cli\""));
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn settings_from_ai_config_copies_the_fields() {
        let ai = crate::AiConfig {
            provider: "xai".into(),
            api_key: "k".into(),
            ..crate::AiConfig::default()
        };
        let s = AiSettings::from(&ai);
        assert_eq!(s.provider, "xai");
        assert_eq!(s.api_key, "k");
        assert_eq!(s.endpoint, ai.endpoint);
    }
}
