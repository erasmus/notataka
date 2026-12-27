use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::note::Note;
use crate::title::title_from_markdown;
use crate::vault::Vault;

const MAX: usize = 50;

#[derive(Default, Serialize, Deserialize)]
struct RecentsFile {
    paths: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Recents {
    paths: Vec<PathBuf>,
}

impl Recents {
    pub fn load(path: &Path) -> Self {
        let mut recents = Self::load_keeping_missing(path);
        recents.paths.retain(|p| p.exists());
        recents
    }

    /// As saved, including notes no longer on disk: for a change that still
    /// needs them, such as following a note that was just moved.
    pub fn load_keeping_missing(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let parsed: RecentsFile = match serde_json::from_str(&raw) {
            Ok(parsed) => parsed,
            Err(err) => {
                eprintln!("notataka: ignoring malformed {} ({err})", path.display());
                RecentsFile::default()
            }
        };
        let paths = parsed.paths.into_iter().take(MAX).collect();
        Self { paths }
    }

    pub fn touch(&mut self, note: &Path) {
        let note = note.to_path_buf();
        self.paths.retain(|p| p != &note);
        self.paths.insert(0, note);
        self.paths.truncate(MAX);
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = RecentsFile {
            paths: self.paths.clone(),
        };
        let json = serde_json::to_string_pretty(&file)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        // Temp file and rename: a reader (the bar widget runs `notataka
        // recents`) never sees a half-written file, which loads as an empty
        // list and would wipe the recents on its next save.
        crate::vault::write_atomic(path, &json)
    }

    pub fn remove(&mut self, note: &Path) {
        self.paths.retain(|p| p != note);
    }

    /// Follow a moved note: the entry keeps its position, only the path changes.
    pub fn rename(&mut self, old: &Path, new: &Path) {
        for p in &mut self.paths {
            if p == old {
                *p = new.to_path_buf();
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &PathBuf> {
        self.paths.iter()
    }
}

/// Recents as display notes (newest first). Skips paths that cannot be read.
pub fn notes_from_recents(vault: &Vault, recents: &Recents) -> Vec<Note> {
    recents
        .iter()
        .filter_map(|path| {
            let content = vault.read(path).ok()?;
            let modified = fs::metadata(path)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some(Note {
                path: path.clone(),
                title: title_from_markdown(&content),
                modified,
                raw: crate::raw::is_raw_note(&content),
                snippet: crate::snippet::snippet_from_markdown(&content),
                preview: crate::snippet::tile_preview(&content),
                folder: crate::folders::folder_of(vault.root(), path),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_unshifts_and_caps_at_50() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("recents.json");
        let mut r = Recents::load(&store);
        for i in 0..55 {
            let p = dir.path().join(format!("{i}.md"));
            std::fs::write(&p, "x").unwrap();
            r.touch(&p);
        }
        r.save(&store).unwrap();
        let loaded = Recents::load(&store);
        assert_eq!(loaded.iter().count(), 50);
        assert_eq!(loaded.iter().next().unwrap().file_name().unwrap(), "54.md");
    }

    #[test]
    fn load_drops_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone.md");
        let stay = dir.path().join("stay.md");
        std::fs::write(&stay, "x").unwrap();
        let mut r = Recents::load(&dir.path().join("r.json"));
        r.touch(&gone);
        r.touch(&stay);
        r.save(&dir.path().join("r.json")).unwrap();
        std::fs::remove_file(&stay).ok();
        let loaded = Recents::load(&dir.path().join("r.json"));
        assert_eq!(loaded.iter().count(), 0);
    }

    #[test]
    fn retouch_moves_to_front() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut r = Recents::default();
        r.touch(&a);
        r.touch(&b);
        r.touch(&a);
        assert_eq!(r.iter().next().unwrap(), &a);
        assert_eq!(r.iter().count(), 2);
    }

    #[test]
    fn remove_drops_path_and_keeps_others() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut r = Recents::default();
        r.touch(&a);
        r.touch(&b);
        r.remove(&b);
        let paths: Vec<_> = r.iter().cloned().collect();
        assert_eq!(paths, vec![a]);
    }

    #[test]
    fn notes_from_recents_uses_recents_order_and_titles() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::Vault::open(dir.path()).unwrap();
        let older = dir.path().join("older.md");
        let newer = dir.path().join("newer.md");
        std::fs::write(&older, "# Grocery list\n\nmilk").unwrap();
        std::fs::write(&newer, "Plain first line\n\nbody").unwrap();
        let mut r = Recents::default();
        r.touch(&older);
        r.touch(&newer);
        let notes = notes_from_recents(&vault, &r);
        let titles: Vec<_> = notes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, vec!["Plain first line", "Grocery list"]);
        assert_eq!(notes[0].path, newer);
        assert_eq!(notes[1].path, older);
    }

    #[test]
    fn notes_from_recents_skips_unreadable_paths() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::Vault::open(dir.path()).unwrap();
        let gone = dir.path().join("gone.md");
        let stay = dir.path().join("stay.md");
        std::fs::write(&gone, "# Gone").unwrap();
        std::fs::write(&stay, "# Stay").unwrap();
        let mut r = Recents::default();
        r.touch(&gone);
        r.touch(&stay);
        std::fs::remove_file(&gone).unwrap();
        let notes = notes_from_recents(&vault, &r);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Stay");
        assert_eq!(notes[0].path, stay);
    }

    #[test]
    fn notes_from_recents_empty_when_no_recents() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("ignored.md"), "# Not recent").unwrap();
        let notes = notes_from_recents(&vault, &Recents::default());
        assert!(notes.is_empty());
    }

    #[test]
    fn rename_follows_a_moved_note() {
        let mut r = Recents::default();
        r.touch(Path::new("/v/a.md"));
        r.touch(Path::new("/v/b.md"));
        r.rename(Path::new("/v/a.md"), Path::new("/v/work/a.md"));
        let paths: Vec<_> = r.iter().cloned().collect();
        assert_eq!(
            paths,
            vec![PathBuf::from("/v/b.md"), PathBuf::from("/v/work/a.md")]
        );
    }
}
