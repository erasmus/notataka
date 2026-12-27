//! Small pieces of window state kept in `~/.local/state/notataka/`, not in
//! `config.toml`: which notes are pinned. Plain text, so the bar plugin can
//! read it without a JSON parser.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::xdg_state_home;

pub const MAX_PINS: usize = 3;

pub fn pins_path() -> PathBuf {
    xdg_state_home().join("notataka/pins")
}

fn write_state(path: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::vault::write_atomic(path, body)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinChange {
    Pinned,
    Unpinned,
    /// Already three pins; nothing changed.
    Full,
}

/// Pinned notes, oldest pin first, at most [`MAX_PINS`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    paths: Vec<PathBuf>,
}

impl Pins {
    /// One absolute path per line. Missing files and duplicates are dropped,
    /// so a note deleted outside Notataka does not hold a pin slot.
    pub fn load(path: &Path) -> Self {
        let raw = fs::read_to_string(path).unwrap_or_default();
        let mut paths: Vec<PathBuf> = Vec::new();
        for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let p = PathBuf::from(line);
            if p.is_file() && !paths.contains(&p) && paths.len() < MAX_PINS {
                paths.push(p);
            }
        }
        Self { paths }
    }

    /// Every listed path, existing or not: for following a note that was
    /// just moved or trashed, whose old path is already gone.
    pub fn load_unchecked(path: &Path) -> Self {
        let raw = fs::read_to_string(path).unwrap_or_default();
        let mut paths: Vec<PathBuf> = Vec::new();
        for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let p = PathBuf::from(line);
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        Self { paths }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut body = String::new();
        for p in &self.paths {
            body.push_str(&p.to_string_lossy());
            body.push('\n');
        }
        write_state(path, &body)
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| p == path)
    }

    pub fn toggle(&mut self, path: &Path) -> PinChange {
        if let Some(i) = self.paths.iter().position(|p| p == path) {
            self.paths.remove(i);
            return PinChange::Unpinned;
        }
        if self.paths.len() >= MAX_PINS {
            return PinChange::Full;
        }
        self.paths.push(path.to_path_buf());
        PinChange::Pinned
    }

    /// Pin `path` at `place`, or last when there are fewer. Does nothing when
    /// it is pinned already or there is no room.
    pub fn insert(&mut self, place: usize, path: &Path) {
        if !self.contains(path) && self.paths.len() < MAX_PINS {
            let place = place.min(self.paths.len());
            self.paths.insert(place, path.to_path_buf());
        }
    }

    /// The pin after `current`, wrapping; the first pin when `current` is not pinned.
    pub fn next_after(&self, current: &Path) -> Option<&Path> {
        let i = match self.paths.iter().position(|p| p == current) {
            Some(i) => (i + 1) % self.paths.len(),
            None => 0,
        };
        self.paths.get(i).map(PathBuf::as_path)
    }

    /// Follow a moved or restored note. Returns whether anything changed.
    pub fn rename(&mut self, from: &Path, to: &Path) -> bool {
        match self.paths.iter_mut().find(|p| p.as_path() == from) {
            Some(p) => {
                *p = to.to_path_buf();
                true
            }
            None => false,
        }
    }

    /// Drop a trashed or deleted note. Returns whether it was pinned.
    pub fn remove(&mut self, path: &Path) -> bool {
        let before = self.paths.len();
        self.paths.retain(|p| p != path);
        self.paths.len() != before
    }
}

/// What the bar dropdown shows for a pin: the note as plain text, without
/// frontmatter or hidden comment lines, stopping at `## Transcript` (the
/// transcript is only shown when there is nothing above it).
pub fn pin_preview(markdown: &str) -> String {
    let body = crate::title::skip_frontmatter(markdown);
    let visible = |s: &str| {
        s.lines()
            .filter(|l| {
                let t = l.trim();
                !(t.starts_with("<!--") && t.ends_with("-->"))
                    && !crate::process::is_transcript_link_line(t)
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };
    let cut = body
        .split_inclusive('\n')
        .scan(0usize, |at, line| {
            let start = *at;
            *at += line.len();
            Some((start, line))
        })
        .find(|(_, line)| crate::transcribe::is_transcript_heading(line))
        .map(|(start, line)| (start, start + line.len()));
    match cut {
        Some((start, heading_end)) => {
            let above = visible(&body[..start]);
            if above.is_empty() {
                visible(body.get(heading_end..).unwrap_or(""))
            } else {
                above
            }
        }
        None => visible(body),
    }
}

/// How many words of a pin the bar dropdown shows before "Open full note".
pub const PIN_EXCERPT_WORDS: usize = 60;

/// The first `max` words of `text`, keeping its line breaks; `None` when the
/// text already fits. A cut ends right after the last kept word, with an
/// ellipsis.
pub fn first_words(text: &str, max: usize) -> Option<String> {
    let mut words = 0;
    let mut in_word = false;
    let mut kept_end = 0;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if in_word && words == max {
                kept_end = i;
            }
            in_word = false;
        } else if !in_word {
            if words == max {
                return Some(format!("{}…", &text[..kept_end]));
            }
            in_word = true;
            words += 1;
        }
    }
    None
}

/// `notataka pins`: a JSON array of `{path, title, body}` for the bar dropdown.
pub fn pins_json(pins: &Pins) -> String {
    let items: Vec<serde_json::Value> = pins
        .paths()
        .iter()
        .filter_map(|p| {
            let md = fs::read_to_string(p).ok()?;
            let body = pin_preview(&md);
            let excerpt = first_words(&body, PIN_EXCERPT_WORDS);
            Some(serde_json::json!({
                "path": p.to_string_lossy(),
                "title": crate::title::title_from_markdown(&md),
                "truncated": excerpt.is_some(),
                "body": excerpt.unwrap_or(body),
            }))
        })
        .collect();
    serde_json::Value::Array(items).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_preview_is_the_note_above_the_transcript() {
        let md = "---\ntags: [a]\n---\nTodo\n\n- [ ] milk\n<!-- cleanup: ollama -->\n## Summary\nok\n\n## Transcript\nlong words\n";
        assert_eq!(pin_preview(md), "Todo\n\n- [ ] milk\n## Summary\nok");
    }

    #[test]
    fn pin_preview_handles_crlf_and_multibyte_text() {
        let md = "a\r\nb\r\ncafé\r\n## Transcript\r\nwords\r\n";
        assert_eq!(pin_preview(md), "a\nb\ncafé");
    }

    #[test]
    fn moved_or_trashed_pins_are_followed_with_load_unchecked() {
        let (dir, p) = notes(1);
        let file = dir.path().join("pins");
        let mut pins = Pins::default();
        pins.toggle(&p[0]);
        pins.save(&file).unwrap();
        let moved = dir.path().join("folder/n0.md");
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(&p[0], &moved).unwrap();
        assert!(Pins::load(&file).paths().is_empty());
        let mut raw = Pins::load_unchecked(&file);
        assert!(raw.rename(&p[0], &moved));
        raw.save(&file).unwrap();
        assert_eq!(Pins::load(&file).paths(), &[moved]);
    }

    #[test]
    fn pin_preview_of_a_raw_note_is_its_transcript() {
        let md = "## Transcript\n_2026-09-27 10:00_\n\nhello there\n";
        assert_eq!(pin_preview(md), "_2026-09-27 10:00_\n\nhello there");
    }

    #[test]
    fn pins_json_lists_path_title_and_body() {
        let (_dir, p) = notes(1);
        fs::write(&p[0], "Groceries\n\n- [x] eggs\n").unwrap();
        let mut pins = Pins::default();
        pins.toggle(&p[0]);
        let v: serde_json::Value = serde_json::from_str(&pins_json(&pins)).unwrap();
        assert_eq!(v[0]["title"], "Groceries");
        assert_eq!(v[0]["body"], "Groceries\n\n- [x] eggs");
        assert_eq!(v[0]["truncated"], false);
        assert_eq!(v[0]["path"], p[0].to_string_lossy().as_ref());
    }

    #[test]
    fn pins_json_cuts_a_long_pin_and_says_so() {
        let (_dir, p) = notes(1);
        let long = (1..=100)
            .map(|i| format!("w{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        fs::write(&p[0], format!("Long\n\n{long}\n")).unwrap();
        let mut pins = Pins::default();
        pins.toggle(&p[0]);
        let v: serde_json::Value = serde_json::from_str(&pins_json(&pins)).unwrap();
        assert_eq!(v[0]["truncated"], true);
        let body = v[0]["body"].as_str().unwrap();
        assert!(body.starts_with("Long\n\nw1 w2"));
        assert!(body.ends_with("w59…"), "{body}");
    }

    #[test]
    fn first_words_keeps_line_breaks_and_leaves_short_text_alone() {
        assert_eq!(first_words("a b\n\nc d", 3), Some("a b\n\nc…".into()));
        assert_eq!(first_words("one two\nthree", 2), Some("one two…".into()));
        assert_eq!(first_words("one two", 2), None);
        assert_eq!(first_words("one two  \n", 2), None);
        assert_eq!(
            first_words("café crème brûlée", 2),
            Some("café crème…".into())
        );
    }

    fn notes(n: usize) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let paths = (0..n)
            .map(|i| {
                let p = dir.path().join(format!("n{i}.md"));
                fs::write(&p, "x").unwrap();
                p
            })
            .collect();
        (dir, paths)
    }

    #[test]
    fn at_most_three_pins() {
        let (_dir, p) = notes(4);
        let mut pins = Pins::default();
        for path in &p[..3] {
            assert_eq!(pins.toggle(path), PinChange::Pinned);
        }
        assert_eq!(pins.toggle(&p[3]), PinChange::Full);
        assert_eq!(pins.paths().len(), 3);
        assert_eq!(pins.toggle(&p[1]), PinChange::Unpinned);
        assert_eq!(pins.toggle(&p[3]), PinChange::Pinned);
        assert_eq!(pins.paths(), &[p[0].clone(), p[2].clone(), p[3].clone()]);
    }

    #[test]
    fn cycle_wraps_and_starts_at_the_first_pin() {
        let (_dir, p) = notes(3);
        let mut pins = Pins::default();
        assert_eq!(pins.next_after(&p[0]), None);
        pins.toggle(&p[0]);
        pins.toggle(&p[1]);
        assert_eq!(pins.next_after(&p[2]), Some(p[0].as_path()));
        assert_eq!(pins.next_after(&p[0]), Some(p[1].as_path()));
        assert_eq!(pins.next_after(&p[1]), Some(p[0].as_path()));
    }

    #[test]
    fn load_drops_missing_files_duplicates_and_extras() {
        let (dir, p) = notes(4);
        let file = dir.path().join("pins");
        let body = format!(
            "{}\n{}\n/nowhere/gone.md\n{}\n\n{}\n{}\n",
            p[0].display(),
            p[0].display(),
            p[1].display(),
            p[2].display(),
            p[3].display()
        );
        fs::write(&file, body).unwrap();
        let pins = Pins::load(&file);
        assert_eq!(pins.paths(), &[p[0].clone(), p[1].clone(), p[2].clone()]);
    }

    #[test]
    fn save_then_load_round_trips() {
        let (dir, p) = notes(2);
        let file = dir.path().join("state/pins");
        let mut pins = Pins::default();
        pins.toggle(&p[1]);
        pins.toggle(&p[0]);
        pins.save(&file).unwrap();
        assert_eq!(Pins::load(&file), pins);
    }

    #[test]
    fn rename_and_remove_follow_the_note() {
        let (_dir, p) = notes(3);
        let mut pins = Pins::default();
        pins.toggle(&p[0]);
        assert!(pins.rename(&p[0], &p[2]));
        assert!(pins.contains(&p[2]));
        assert!(!pins.rename(&p[1], &p[0]));
        assert!(pins.remove(&p[2]));
        assert!(!pins.remove(&p[2]));
    }

    #[test]
    fn pin_preview_leaves_the_transcript_link_out() {
        let md = "# T\n\n<!-- cleanup: x -->\n- [ ] milk\n\n[Transcript \u{b7} h](../.transcripts/s.txt)\n";
        assert_eq!(pin_preview(md), "# T\n\n- [ ] milk");
    }
}
