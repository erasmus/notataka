use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    if path == "~" {
        return home_dir();
    }
    PathBuf::from(path)
}

/// `path` relative to the vault root, also when one of them was reached
/// through a symlink or with `..`. `None` for a path outside the vault.
pub fn vault_relative(vault_root: &Path, path: &Path) -> Option<PathBuf> {
    if let Ok(rel) = path.strip_prefix(vault_root) {
        return Some(rel.to_path_buf());
    }
    let root = vault_root.canonicalize().ok()?;
    let dir = path.parent()?.canonicalize().ok()?;
    dir.join(path.file_name()?)
        .strip_prefix(&root)
        .ok()
        .map(Path::to_path_buf)
}

pub fn default_vault_path() -> PathBuf {
    home_dir().join("Notes")
}

pub fn recents_path() -> PathBuf {
    xdg_state_home().join("notataka/recents.json")
}

pub fn config_path() -> PathBuf {
    xdg_config_home().join("notataka/config.toml")
}

pub fn omarchy_colors_toml() -> PathBuf {
    xdg_state_home().join("omarchy/current/theme/colors.toml")
}

pub fn xdg_state_home() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/state"))
}

pub fn xdg_config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn relative_time(modified: std::time::SystemTime, now: std::time::SystemTime) -> String {
    let Ok(delta) = now.duration_since(modified) else {
        return "just now".to_string();
    };
    let secs = delta.as_secs();
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn expand_tilde_makes_absolute_suffix() {
        let p = expand_tilde("~/Vault");
        assert!(p.is_absolute());
        assert!(p.ends_with("Vault"));
    }

    #[test]
    fn relative_time_buckets() {
        let now = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert_eq!(relative_time(now, now), "just now");
        assert_eq!(relative_time(now - Duration::from_secs(120), now), "2m");
        assert_eq!(relative_time(now - Duration::from_secs(7200), now), "2h");
        assert_eq!(relative_time(now - Duration::from_secs(172800), now), "2d");
    }
}
