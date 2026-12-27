#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use notataka_core::Note;

#[cfg(test)]
pub fn next_after_trash(notes: &[Note], trashed: &Path) -> Option<PathBuf> {
    match notes.iter().position(|n| n.path == trashed) {
        Some(idx) => notes
            .get(idx + 1)
            .or_else(|| idx.checked_sub(1).and_then(|i| notes.get(i)))
            .map(|n| n.path.clone()),
        None => notes.first().map(|n| n.path.clone()),
    }
}

/// First surviving row after the last trashed one, else the nearest surviving row above.
pub fn next_after_trashing(notes: &[Note], trashed: &[PathBuf]) -> Option<PathBuf> {
    let is_gone = |n: &Note| trashed.iter().any(|t| t == &n.path);
    let last = notes.iter().rposition(is_gone)?;
    notes[last + 1..]
        .iter()
        .find(|n| !is_gone(n))
        .or_else(|| notes[..last].iter().rev().find(|n| !is_gone(n)))
        .map(|n| n.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn note(name: &str) -> Note {
        Note {
            path: PathBuf::from(name),
            title: name.to_string(),
            modified: SystemTime::UNIX_EPOCH,
            raw: false,
            snippet: String::new(),
            preview: String::new(),
            folder: None,
        }
    }

    #[test]
    fn prefers_the_following_row() {
        let notes = vec![note("a.md"), note("b.md"), note("c.md")];
        assert_eq!(
            next_after_trash(&notes, Path::new("b.md")),
            Some(PathBuf::from("c.md"))
        );
    }

    #[test]
    fn falls_back_to_the_previous_row() {
        let notes = vec![note("a.md"), note("b.md")];
        assert_eq!(
            next_after_trash(&notes, Path::new("b.md")),
            Some(PathBuf::from("a.md"))
        );
    }

    #[test]
    fn last_note_leaves_the_list_empty() {
        let notes = vec![note("only.md")];
        assert_eq!(next_after_trash(&notes, Path::new("only.md")), None);
    }

    #[test]
    fn unsaved_note_keeps_the_first_listed() {
        let notes = vec![note("a.md"), note("b.md")];
        assert_eq!(
            next_after_trash(&notes, Path::new("scratch.md")),
            Some(PathBuf::from("a.md"))
        );
    }

    #[test]
    fn next_after_trashing_skips_every_trashed_row() {
        let notes = vec![note("a.md"), note("b.md"), note("c.md"), note("d.md")];
        let trashed = vec![PathBuf::from("b.md"), PathBuf::from("c.md")];
        assert_eq!(
            next_after_trashing(&notes, &trashed),
            Some(PathBuf::from("d.md"))
        );
    }

    #[test]
    fn next_after_trashing_falls_back_to_the_row_above() {
        let notes = vec![note("a.md"), note("b.md"), note("c.md")];
        let trashed = vec![PathBuf::from("b.md"), PathBuf::from("c.md")];
        assert_eq!(
            next_after_trashing(&notes, &trashed),
            Some(PathBuf::from("a.md"))
        );
    }

    #[test]
    fn next_after_trashing_everything_is_none() {
        let notes = vec![note("a.md"), note("b.md")];
        let trashed = vec![PathBuf::from("a.md"), PathBuf::from("b.md")];
        assert_eq!(next_after_trashing(&notes, &trashed), None);
    }

    #[test]
    fn next_after_trashing_one_matches_the_single_form() {
        let notes = vec![note("a.md"), note("b.md"), note("c.md")];
        assert_eq!(
            next_after_trashing(&notes, &[PathBuf::from("b.md")]),
            next_after_trash(&notes, Path::new("b.md"))
        );
    }
}
