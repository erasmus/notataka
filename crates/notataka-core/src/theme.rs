use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where Notataka's colours start before `[theme.colors]` overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeBase {
    /// Follow the current Omarchy theme, live.
    #[default]
    System,
    /// Built-in light theme; ignores Omarchy.
    Paper,
}

impl ThemeBase {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "paper" => Some(Self::Paper),
            _ => None,
        }
    }
}

/// The `[theme]` table of `config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeConfig {
    pub base: ThemeBase,
    /// Override key (`background`, `sidebar`, `foreground`, `dim`, `accent`,
    /// `selection`, `border`) to hex colour.
    pub colors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeColors {
    pub background: String,
    /// Library sidebar; recessed (darker than the page).
    pub sidebar: String,
    pub lighter_background: String,
    pub foreground: String,
    pub dark_foreground: String,
    pub accent: String,
    pub selection: String,
    pub muted: String,
    /// The bin and other destructive controls.
    pub danger: String,
}

impl ThemeColors {
    pub fn tokyo_night() -> Self {
        Self {
            background: "#1a1b26".into(),
            sidebar: "#13141c".into(),
            lighter_background: "#24283b".into(),
            foreground: "#a9b1d6".into(),
            dark_foreground: "#565f89".into(),
            accent: "#7aa2f7".into(),
            selection: "#292e42".into(),
            muted: "#414868".into(),
            danger: "#f7768e".into(),
        }
    }

    /// Warm off-white page, sand sidebar, near-black ink, amber accent.
    pub fn paper() -> Self {
        Self {
            background: "#fbf9f4".into(),
            sidebar: "#f2eee5".into(),
            lighter_background: "#e8e2d5".into(),
            foreground: "#2b2a27".into(),
            dark_foreground: "#7d776b".into(),
            accent: "#c2691c".into(),
            selection: "#e7dfcd".into(),
            muted: "#b8ae9c".into(),
            danger: "#b3261e".into(),
        }
    }

    /// Colours from `config.toml`'s `[theme]`, on top of Omarchy when the base is `system`.
    pub fn load() -> Self {
        Self::resolve(&crate::Config::load().theme, &omarchy_colors_toml())
    }

    pub fn resolve(theme: &ThemeConfig, omarchy: &Path) -> Self {
        let mut colors = match theme.base {
            ThemeBase::System => Self::load_from(omarchy),
            ThemeBase::Paper => Self::paper(),
        };
        colors.apply_overrides(&theme.colors);
        colors
    }

    /// Reads an Omarchy `colors.toml`; missing keys keep Tokyo Night.
    pub fn load_from(path: &Path) -> Self {
        let mut colors = Self::tokyo_night();
        let Ok(raw) = std::fs::read_to_string(path) else {
            return colors;
        };
        let Ok(table) = raw.parse::<toml::Table>() else {
            return colors;
        };
        let get = |key: &str| table.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let pick = |key: &str, dest: &mut String| {
            if let Some(s) = get(key) {
                *dest = s;
            }
        };
        pick("background", &mut colors.background);
        pick("lighter_background", &mut colors.lighter_background);
        pick("foreground", &mut colors.foreground);
        pick("dark_foreground", &mut colors.dark_foreground);
        pick("accent", &mut colors.accent);
        pick("selection", &mut colors.selection);
        pick("muted", &mut colors.muted);
        pick("red", &mut colors.danger);
        colors.sidebar = get("dark_background")
            .or_else(|| darken(&colors.background, 0.25))
            .unwrap_or_else(|| colors.background.clone());
        colors
    }

    /// Whether GTK should draw its own widgets dark. Unparseable backgrounds count as dark.
    pub fn is_dark(&self) -> bool {
        let Some(hex) = normalize_hex(&self.background) else {
            return true;
        };
        let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64;
        let luma = 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
        luma < 128.0
    }

    fn apply_overrides(&mut self, overrides: &BTreeMap<String, String>) {
        for (key, raw) in overrides {
            let dest = match key.as_str() {
                "background" => &mut self.background,
                "sidebar" => &mut self.sidebar,
                "foreground" => &mut self.foreground,
                "dim" => &mut self.dark_foreground,
                "accent" => &mut self.accent,
                "selection" => &mut self.selection,
                "border" => &mut self.muted,
                "danger" => &mut self.danger,
                _ => {
                    eprintln!("notataka: unknown [theme.colors] key {key:?}; ignoring");
                    continue;
                }
            };
            match normalize_hex(raw) {
                Some(hex) => *dest = hex,
                None => eprintln!(
                    "notataka: [theme.colors] {key} = {raw:?} is not #rgb or #rrggbb; ignoring"
                ),
            }
        }
    }
}

/// `#rgb` or `#rrggbb` (any case, surrounding space allowed) to lowercase `#rrggbb`.
pub fn normalize_hex(raw: &str) -> Option<String> {
    let digits = raw.trim().strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    Some(format!("#{}", long.to_ascii_lowercase()))
}

/// Mixes `hex` toward black by `amount` (0..=1).
fn darken(hex: &str, amount: f64) -> Option<String> {
    let long = normalize_hex(hex)?;
    let channel = |i: usize| {
        let v = u8::from_str_radix(&long[i..i + 2], 16).unwrap_or(0) as f64;
        (v * (1.0 - amount)).round() as u8
    };
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        channel(1),
        channel(3),
        channel(5)
    ))
}

pub fn omarchy_colors_toml() -> PathBuf {
    crate::paths::omarchy_colors_toml()
}

/// The theme hook runs `pkill -USR1 -x notataka`, which reaches every process
/// named notataka: also `notataka inbox`, `notataka transcribe` and `notataka cleanup`, for
/// which the default action of SIGUSR1 is to die mid-job. Call this
/// first thing in `main`; the GUI installs its own handler afterwards.
pub fn ignore_theme_signal() {
    // SAFETY: setting a signal's disposition to "ignore" has no preconditions.
    unsafe {
        libc::signal(libc::SIGUSR1, libc::SIG_IGN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_omarchy_colors_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("colors.toml");
        std::fs::write(
            &path,
            r##"
mode = "dark"
accent = "#7aa2f7"
selection = "#292e42"
muted = "#414868"
background = "#1a1b26"
lighter_background = "#24283b"
foreground = "#a9b1d6"
dark_foreground = "#565f89"
"##,
        )
        .unwrap();
        let t = ThemeColors::load_from(&path);
        assert_eq!(t.accent, "#7aa2f7");
        assert_eq!(t.background, "#1a1b26");
    }

    #[test]
    fn missing_file_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let t = ThemeColors::load_from(&dir.path().join("nope.toml"));
        assert_eq!(t, ThemeColors::tokyo_night());
    }

    fn omarchy(dir: &tempfile::TempDir, body: &str) -> PathBuf {
        let path = dir.path().join("colors.toml");
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn danger_comes_from_omarchy_red() {
        let dir = tempfile::tempdir().unwrap();
        let path = omarchy(&dir, "red = \"#ff0000\"\n");
        assert_eq!(ThemeColors::load_from(&path).danger, "#ff0000");
    }

    #[test]
    fn danger_has_a_fallback_a_paper_value_and_an_override() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.toml");
        assert_eq!(ThemeColors::load_from(&missing).danger, "#f7768e");
        assert_eq!(ThemeColors::paper().danger, "#b3261e");
        let mut theme = ThemeConfig::default();
        theme.colors.insert("danger".into(), "#C00".into());
        assert_eq!(ThemeColors::resolve(&theme, &missing).danger, "#cc0000");
    }

    #[test]
    fn system_sidebar_is_omarchy_dark_background() {
        let dir = tempfile::tempdir().unwrap();
        let path = omarchy(
            &dir,
            "background = \"#2e3440\"\ndark_background = \"#222730\"\n",
        );
        let t = ThemeColors::resolve(&ThemeConfig::default(), &path);
        assert_eq!(t.background, "#2e3440");
        assert_eq!(t.sidebar, "#222730");
    }

    #[test]
    fn system_sidebar_falls_back_to_darkened_background() {
        let dir = tempfile::tempdir().unwrap();
        let path = omarchy(&dir, "background = \"#ffffff\"\n");
        let t = ThemeColors::resolve(&ThemeConfig::default(), &path);
        assert_eq!(t.sidebar, "#bfbfbf");
    }

    #[test]
    fn missing_omarchy_file_uses_recessed_tokyo_night() {
        let dir = tempfile::tempdir().unwrap();
        let t = ThemeColors::resolve(&ThemeConfig::default(), &dir.path().join("nope.toml"));
        assert_eq!(t, ThemeColors::tokyo_night());
        assert_eq!(t.sidebar, "#13141c");
    }

    #[test]
    fn paper_base_ignores_omarchy() {
        let dir = tempfile::tempdir().unwrap();
        let path = omarchy(&dir, "background = \"#000000\"\n");
        let theme = ThemeConfig {
            base: ThemeBase::Paper,
            ..ThemeConfig::default()
        };
        assert_eq!(ThemeColors::resolve(&theme, &path), ThemeColors::paper());
    }

    #[test]
    fn overrides_apply_on_top_of_base() {
        let dir = tempfile::tempdir().unwrap();
        let mut theme = ThemeConfig {
            base: ThemeBase::Paper,
            ..ThemeConfig::default()
        };
        for (k, v) in [
            ("accent", "#FF0000"),
            ("sidebar", "#abc"),
            ("dim", "#111111"),
            ("border", "#222222"),
        ] {
            theme.colors.insert(k.into(), v.into());
        }
        let t = ThemeColors::resolve(&theme, &dir.path().join("nope.toml"));
        assert_eq!(t.accent, "#ff0000");
        assert_eq!(t.sidebar, "#aabbcc");
        assert_eq!(t.dark_foreground, "#111111");
        assert_eq!(t.muted, "#222222");
        assert_eq!(t.background, ThemeColors::paper().background);
    }

    #[test]
    fn invalid_or_unknown_overrides_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let mut theme = ThemeConfig::default();
        theme.colors.insert("accent".into(), "red".into());
        theme.colors.insert("background".into(), "#12345".into());
        theme.colors.insert("sparkle".into(), "#ffffff".into());
        let t = ThemeColors::resolve(&theme, &dir.path().join("nope.toml"));
        assert_eq!(t, ThemeColors::tokyo_night());
    }

    #[test]
    fn is_dark_follows_background_luminance() {
        assert!(ThemeColors::tokyo_night().is_dark());
        assert!(!ThemeColors::paper().is_dark());
        let mut t = ThemeColors::paper();
        t.background = "not a colour".into();
        assert!(t.is_dark());
    }

    #[test]
    fn normalize_hex_accepts_short_and_long_forms() {
        assert_eq!(normalize_hex("#AbC").as_deref(), Some("#aabbcc"));
        assert_eq!(normalize_hex(" #1a1B26 ").as_deref(), Some("#1a1b26"));
        assert_eq!(normalize_hex("1a1b26"), None);
        assert_eq!(normalize_hex("#1a1b2g"), None);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("colors.toml");
        std::fs::write(&path, "accent = \"#ff0000\"\n").unwrap();
        let t = ThemeColors::load_from(&path);
        assert_eq!(t.accent, "#ff0000");
        assert_eq!(t.background, ThemeColors::tokyo_night().background);
    }
}
