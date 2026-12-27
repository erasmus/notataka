//! What the Library grid shows at a location. No GTK.

use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use crate::folders::{in_location, list_folders, Location};
use crate::note::Note;
use crate::recorder::note_stem;
use crate::search::matching;
use crate::snippet::{snippet_from_markdown, tile_preview, PREVIEW_CHARS};
use crate::transcribe::transcript_dir;
use crate::trash::list_trashed;
use crate::vault::Vault;

const TRANSCRIPT_SNIPPET_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryItem {
    Folder { name: String, count: usize },
    Transcripts { count: usize },
    Trash { count: usize },
    Note(Note),
}

/// Items for a location: the folder row, then its notes newest first. The row
/// is the same everywhere, with the same counts, also while `query` has text:
/// a location only filters the notes.
pub fn library_items(
    vault: &Vault,
    location: &Location,
    query: &str,
) -> io::Result<Vec<LibraryItem>> {
    let q = query.trim().to_lowercase();
    let all = vault.list()?;
    let mut items = Vec::new();
    for name in list_folders(vault.root())? {
        let count = all
            .iter()
            .filter(|n| n.folder.as_deref() == Some(name.as_str()))
            .count();
        items.push(LibraryItem::Folder { name, count });
    }
    let transcripts = count_transcripts(vault.root());
    if transcripts > 0 {
        items.push(LibraryItem::Transcripts { count: transcripts });
    }
    let trashed = list_trashed(vault.root()).map(|t| t.len()).unwrap_or(0);
    if trashed > 0 {
        items.push(LibraryItem::Trash { count: trashed });
    }
    let notes: Vec<Note> = match location {
        Location::Top | Location::Folder(_) => {
            let here = all
                .into_iter()
                .filter(|n| in_location(n, location))
                .collect();
            matching(vault, here, query)
        }
        Location::Transcripts => list_transcripts(vault.root(), &all)?
            .into_iter()
            .filter(|n| note_matches(n, &q))
            .collect(),
        Location::Trash => list_trashed_notes(vault)?
            .into_iter()
            .filter(|n| note_matches(n, &q))
            .collect(),
    };
    items.extend(notes.into_iter().map(LibraryItem::Note));
    Ok(items)
}

/// Whether a note's title or its whole file text contains `q_lower` (already
/// trimmed and lowercased). An empty query matches everything. For listings
/// that are not backed by `search()`: the trash and the transcripts.
pub fn note_matches(note: &Note, q_lower: &str) -> bool {
    if q_lower.is_empty() || note.title.to_lowercase().contains(q_lower) {
        return true;
    }
    crate::vault::read_lossy(&note.path)
        .to_lowercase()
        .contains(q_lower)
}

fn transcript_files(vault_root: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let entries = match fs::read_dir(transcript_dir(vault_root)) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    Ok(entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("txt"))
        .collect())
}

fn count_transcripts(vault_root: &Path) -> usize {
    transcript_files(vault_root).map(|f| f.len()).unwrap_or(0)
}

/// `.transcripts/*.txt` as display notes, newest first. The title is the
/// title of the note with the same stem, else the file name. Text that
/// cannot be read as UTF-8 lists with an empty preview.
pub fn list_transcripts(vault_root: &Path, notes: &[Note]) -> io::Result<Vec<Note>> {
    let mut out = Vec::new();
    for entry in transcript_files(vault_root)? {
        let path = entry.path();
        let Some(stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let text = crate::vault::read_lossy(&path);
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = notes
            .iter()
            .find(|n| note_stem(&n.path) == Some(stem.as_str()))
            .map(|n| n.title.clone())
            .unwrap_or_else(|| format!("{stem}.txt"));
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        out.push(Note {
            path,
            title,
            modified,
            raw: false,
            snippet: flat.chars().take(TRANSCRIPT_SNIPPET_CHARS).collect(),
            preview: flat.chars().take(PREVIEW_CHARS).collect(),
            folder: None,
        });
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.modified));
    Ok(out)
}

/// Trashed notes as display notes, most recently trashed first.
pub fn list_trashed_notes(vault: &Vault) -> io::Result<Vec<Note>> {
    let mut out: Vec<Note> = list_trashed(vault.root())?
        .into_iter()
        .map(|t| {
            let body = vault.read(&t.path).unwrap_or_default();
            Note {
                path: t.path,
                title: t.title,
                modified: t.trashed_at,
                raw: false,
                snippet: snippet_from_markdown(&body),
                preview: tile_preview(&body),
                folder: None,
            }
        })
        .collect();
    out.sort_by_key(|n| std::cmp::Reverse(n.modified));
    Ok(out)
}

/// `location` while it still has something to show, else the top level.
pub fn live_location(vault: &Vault, location: &Location) -> Location {
    let alive = match location {
        Location::Top => true,
        Location::Folder(name) => list_folders(vault.root()).is_ok_and(|f| f.contains(name)),
        Location::Transcripts => count_transcripts(vault.root()) > 0,
        Location::Trash => list_trashed(vault.root()).is_ok_and(|t| !t.is_empty()),
    };
    if alive {
        location.clone()
    } else {
        Location::Top
    }
}

/// Where `Ctrl+N` in the Library creates a note: the viewed folder, else the root.
pub fn new_note_folder(location: &Location) -> Option<String> {
    match location {
        Location::Folder(name) => Some(name.clone()),
        _ => None,
    }
}

/// The one list edit that turns `old` into `new`: keep the common head and
/// tail, replace the middle. A grid updated this way keeps the widgets, scroll
/// position, and focus of every item outside the middle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    /// Position in `old` (and `new`) where the middle starts.
    pub at: usize,
    /// How many items of `old` to remove there.
    pub remove: usize,
    /// The items of `new` to insert there.
    pub insert: std::ops::Range<usize>,
}

impl Splice {
    pub fn is_noop(&self) -> bool {
        self.remove == 0 && self.insert.is_empty()
    }
}

pub fn splice_between<T: PartialEq>(old: &[T], new: &[T]) -> Splice {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - head;
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    Splice {
        at: head,
        remove: old.len() - head - tail,
        insert: head..new.len() - tail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_between_equal_lists_changes_nothing() {
        let a = [1, 2, 3];
        let s = splice_between(&a, &a);
        assert_eq!(
            s,
            Splice {
                at: 3,
                remove: 0,
                insert: 3..3
            }
        );
        assert!(s.is_noop());
    }

    #[test]
    fn splice_between_keeps_the_common_head_and_tail() {
        // A note edited in the middle moves to just after the folder tiles.
        let old = ["F", "a", "b", "c", "d"];
        let new = ["F", "c", "a", "b", "d"];
        let s = splice_between(&old, &new);
        assert_eq!(
            s,
            Splice {
                at: 1,
                remove: 3,
                insert: 1..4
            }
        );
        assert!(!s.is_noop());
    }

    #[test]
    fn splice_between_handles_growth_shrinking_and_empty_lists() {
        assert_eq!(
            splice_between(&[1, 2], &[1, 2, 3]),
            Splice {
                at: 2,
                remove: 0,
                insert: 2..3
            }
        );
        assert_eq!(
            splice_between(&[1, 2, 3], &[1, 3]),
            Splice {
                at: 1,
                remove: 1,
                insert: 1..1
            }
        );
        assert_eq!(
            splice_between::<i32>(&[], &[1]),
            Splice {
                at: 0,
                remove: 0,
                insert: 0..1
            }
        );
        assert_eq!(
            splice_between(&[1], &[]),
            Splice {
                at: 0,
                remove: 1,
                insert: 0..0
            }
        );
        // Head and tail never overlap: [1,1] -> [1] is one removal.
        assert_eq!(
            splice_between(&[1, 1], &[1]),
            Splice {
                at: 1,
                remove: 1,
                insert: 1..1
            }
        );
    }
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    fn write(root: &Path, rel: &str, body: &str, age_secs: u64) -> PathBuf {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_secs);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
        path
    }

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    fn titles(items: &[LibraryItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                LibraryItem::Folder { name, count } => format!("[{name} {count}]"),
                LibraryItem::Transcripts { count } => format!("[transcripts {count}]"),
                LibraryItem::Trash { count } => format!("[trash {count}]"),
                LibraryItem::Note(n) => n.title.clone(),
            })
            .collect()
    }

    #[test]
    fn top_lists_folders_then_every_note_newest_first() {
        let (dir, vault) = vault();
        write(dir.path(), "2026-09-01-000000-aaaa.md", "# Old root\n", 300);
        write(
            dir.path(),
            "work/2026-09-02-000000-bbbb.md",
            "# In work\n",
            100,
        );
        write(
            dir.path(),
            "Home/2026-09-03-000000-cccc.md",
            "# In home\n",
            200,
        );
        let items = library_items(&vault, &Location::Top, "").unwrap();
        assert_eq!(
            titles(&items),
            ["[Home 1]", "[work 1]", "In work", "In home", "Old root"]
        );
    }

    #[test]
    fn transcripts_and_trash_are_in_the_row_only_when_not_empty() {
        let (dir, vault) = vault();
        let a = write(dir.path(), "2026-09-01-000000-aaaa.md", "# A\n", 10);
        write(dir.path(), "2026-09-02-000000-bbbb.md", "# B\n", 20);
        assert_eq!(
            titles(&library_items(&vault, &Location::Top, "").unwrap()),
            ["A", "B"]
        );
        write(
            dir.path(),
            ".transcripts/2026-09-02-000000-bbbb.txt",
            "spoken",
            5,
        );
        vault.trash(&a).unwrap();
        assert_eq!(
            titles(&library_items(&vault, &Location::Top, "").unwrap()),
            ["[transcripts 1]", "[trash 1]", "B"]
        );
    }

    #[test]
    fn a_folder_filters_the_notes_and_keeps_the_row() {
        let (dir, vault) = vault();
        write(dir.path(), "2026-09-01-000000-aaaa.md", "# Root\n", 10);
        write(
            dir.path(),
            "work/2026-09-02-000000-bbbb.md",
            "# In work\n",
            20,
        );
        let items = library_items(&vault, &Location::Folder("work".into()), "").unwrap();
        assert_eq!(titles(&items), ["[work 1]", "In work"]);
        let items = library_items(&vault, &Location::Folder("work".into()), "work").unwrap();
        assert_eq!(titles(&items), ["[work 1]", "In work"]);
        let items = library_items(&vault, &Location::Folder("work".into()), "Root").unwrap();
        assert_eq!(titles(&items), ["[work 1]"]);
    }

    #[test]
    fn a_query_matches_title_and_body_and_keeps_the_row_and_its_counts() {
        let (dir, vault) = vault();
        write(
            dir.path(),
            "2026-09-01-000000-aaaa.md",
            "# Grocery\n\nmilk\n",
            10,
        );
        write(
            dir.path(),
            "work/2026-09-02-000000-bbbb.md",
            "# Other\n\nMILK toast\n",
            20,
        );
        write(dir.path(), "2026-09-03-000000-cccc.md", "# Unrelated\n", 30);
        let items = library_items(&vault, &Location::Top, " milk ").unwrap();
        assert_eq!(titles(&items), ["[work 1]", "Grocery", "Other"]);
    }

    #[test]
    fn trash_lists_trashed_notes_newest_first() {
        let (dir, vault) = vault();
        let a = write(
            dir.path(),
            "2026-09-01-000000-aaaa.md",
            "# A\n\nbody a\n",
            10,
        );
        let b = write(
            dir.path(),
            "2026-09-02-000000-bbbb.md",
            "# B\n\nbody b\n",
            20,
        );
        vault.trash(&a).unwrap();
        vault.trash(&b).unwrap();
        // Both were trashed just now; backdate A so B is the newer one.
        let trashed_a = crate::trash::list_trashed(dir.path())
            .unwrap()
            .into_iter()
            .find(|t| t.title == "A")
            .unwrap();
        crate::trash::set_trashed_at(
            &trashed_a.path,
            SystemTime::now() - Duration::from_secs(3600),
        )
        .unwrap();
        let items = library_items(&vault, &Location::Trash, "").unwrap();
        assert_eq!(titles(&items), ["[trash 2]", "B", "A"]);
        let LibraryItem::Note(n) = &items[2] else {
            panic!("note")
        };
        assert_eq!(n.preview, "body a");
        assert!(n.path.starts_with(dir.path().join(".trash")));
        assert_eq!(
            titles(&library_items(&vault, &Location::Trash, "zzz").unwrap()),
            ["[trash 2]"]
        );
        // A word only in the body of a trashed note still matches.
        assert_eq!(
            titles(&library_items(&vault, &Location::Trash, "BODY b").unwrap()),
            ["[trash 2]", "B"]
        );
    }

    #[test]
    fn transcripts_take_the_title_of_their_note() {
        let (dir, vault) = vault();
        write(
            dir.path(),
            "2026-09-02-000000-bbbb.md",
            "# Call with Pieter\n",
            20,
        );
        write(
            dir.path(),
            ".transcripts/2026-09-02-000000-bbbb.txt",
            "okay   so\nPieter says",
            5,
        );
        let items = library_items(&vault, &Location::Transcripts, "").unwrap();
        assert_eq!(titles(&items), ["[transcripts 1]", "Call with Pieter"]);
        let LibraryItem::Note(n) = &items[1] else {
            panic!("note")
        };
        assert_eq!(n.preview, "okay so Pieter says");
        assert!(!n.raw);
        let hit = library_items(&vault, &Location::Transcripts, "PIETER says").unwrap();
        assert_eq!(titles(&hit), ["[transcripts 1]", "Call with Pieter"]);
        assert_eq!(
            titles(&library_items(&vault, &Location::Transcripts, "zzz").unwrap()),
            ["[transcripts 1]"]
        );
    }

    #[test]
    fn transcripts_match_a_word_beyond_the_preview() {
        let (dir, vault) = vault();
        let long = format!("{} needle", "word ".repeat(100));
        write(
            dir.path(),
            ".transcripts/2026-09-02-000000-bbbb.txt",
            &long,
            5,
        );
        let hit = library_items(&vault, &Location::Transcripts, "needle").unwrap();
        assert_eq!(hit.len(), 2, "the row's Transcripts and the match");
    }

    #[test]
    fn orphan_transcript_is_titled_by_file_name() {
        let (dir, vault) = vault();
        write(
            dir.path(),
            ".transcripts/2026-09-02-000000-bbbb.txt",
            "words",
            5,
        );
        write(dir.path(), ".transcripts/notes.json", "{}", 5);
        let items = library_items(&vault, &Location::Transcripts, "").unwrap();
        assert_eq!(
            titles(&items),
            ["[transcripts 1]", "2026-09-02-000000-bbbb.txt"]
        );
    }

    #[test]
    fn unreadable_transcript_still_lists() {
        let (dir, vault) = vault();
        let path = dir.path().join(".transcripts/2026-09-02-000000-bbbb.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Not UTF-8: it lists, with what can be read of it.
        fs::write(&path, b"caf\xe9 words").unwrap();
        let items = library_items(&vault, &Location::Transcripts, "").unwrap();
        let LibraryItem::Note(n) = &items[1] else {
            panic!("note")
        };
        assert_eq!(n.preview, "caf\u{fffd} words");
    }

    #[test]
    fn a_vanished_location_falls_back_to_top() {
        let (dir, vault) = vault();
        write(dir.path(), "work/2026-09-02-000000-bbbb.md", "# W\n", 20);
        assert_eq!(
            live_location(&vault, &Location::Folder("work".into())),
            Location::Folder("work".into())
        );
        assert_eq!(
            live_location(&vault, &Location::Folder("gone".into())),
            Location::Top
        );
        assert_eq!(live_location(&vault, &Location::Trash), Location::Top);
        assert_eq!(live_location(&vault, &Location::Transcripts), Location::Top);
        assert_eq!(live_location(&vault, &Location::Top), Location::Top);
    }

    #[test]
    fn new_notes_land_in_the_viewed_folder_else_the_root() {
        assert_eq!(
            new_note_folder(&Location::Folder("work".into())),
            Some("work".to_string())
        );
        assert_eq!(new_note_folder(&Location::Top), None);
        assert_eq!(new_note_folder(&Location::Trash), None);
        assert_eq!(new_note_folder(&Location::Transcripts), None);
    }

    #[test]
    fn an_empty_vault_has_no_items() {
        let (_dir, vault) = vault();
        assert!(library_items(&vault, &Location::Top, "")
            .unwrap()
            .is_empty());
    }
}
