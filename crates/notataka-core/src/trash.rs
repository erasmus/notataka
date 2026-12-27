//! In-vault trash: `<vault>/.trash/`. Trashing moves the note and its
//! audio and transcript sidecars there; restore moves them back.
//!
//! Layout inside `.trash/`: `<slot>.md`, `<slot>.wav`, `<slot>.txt`, and
//! `<slot>.origin` holding the note's path relative to the vault root so a
//! note from a subfolder goes back to that subfolder. The slot is the note's
//! stem, or `<stem>~2`, `<stem>~3`, … when that is taken, so trashing never
//! replaces an earlier trashed note. The `.origin` file's modification time
//! is when the note was trashed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::recorder::{audio_path, note_stem};
use crate::title::title_from_markdown;
use crate::transcribe::transcript_path;

/// How long a trashed note is kept before `purge_trash` removes it.
pub const TRASH_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How long the "Moved to trash · Undo" bar stays up.
pub const UNDO_WINDOW: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedNote {
    /// `<vault>/.trash/<stem>.md`
    pub path: PathBuf,
    pub title: String,
    pub trashed_at: SystemTime,
}

pub fn trash_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".trash")
}

fn stem_of(path: &Path) -> io::Result<&str> {
    note_stem(path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "note path has no stem"))
}

fn origin_path(trash: &Path, stem: &str) -> PathBuf {
    trash.join(format!("{stem}.origin"))
}

/// True for `a/b.md`-style paths: no root, prefix, `..`, or `.` components.
fn is_plain_relative(path: &Path) -> bool {
    use std::path::Component;
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Rename that treats a missing source as nothing to move.
fn move_if_present(from: &Path, to: &Path) -> io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(from, to)
}

/// First free slot in the trash for `stem`: the stem itself, else `stem~N`.
fn free_slot(trash: &Path, stem: &str) -> String {
    let taken = |slot: &str| {
        ["md", "wav", "txt", "origin"]
            .iter()
            .any(|ext| trash.join(format!("{slot}.{ext}")).exists())
    };
    if !taken(stem) {
        return stem.to_string();
    }
    (2..)
        .map(|n| format!("{stem}~{n}"))
        .find(|slot| !taken(slot))
        .expect("an unbounded range has a free slot")
}

/// True when a note named `<stem>.md` exists anywhere in the vault.
/// Hidden directories (`.trash`, `.audio`, …) are not notes.
fn stem_in_vault(dir: &Path, stem: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let file = format!("{stem}.md");
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            return false;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => stem_in_vault(&entry.path(), stem),
            Ok(_) => *name == file,
            Err(_) => false,
        }
    })
}

/// Moves `note_path` and its sidecars into the trash. Returns the trashed
/// note's path. An earlier trashed note with the same name is kept.
pub fn trash_note(vault_root: &Path, note_path: &Path) -> io::Result<PathBuf> {
    let stem = stem_of(note_path)?;
    // Only a vault note can be restored to where it came from; anything else
    // would be swallowed by the vault and purged after 30 days.
    if crate::paths::vault_relative(vault_root, note_path).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not in the vault", note_path.display()),
        ));
    }
    let trash = trash_dir(vault_root);
    crate::vault::create_private_dir(&trash)?;
    let rel = crate::paths::vault_relative(vault_root, note_path)
        .filter(|rel| is_plain_relative(rel))
        .unwrap_or_else(|| PathBuf::from(format!("{stem}.md")));
    let slot = free_slot(&trash, stem);
    let dest = trash.join(format!("{slot}.md"));
    // The origin first: it is both where the note goes back to and
    // when it was trashed. Written last, a crash or a failing sidecar move
    // left a trashed note that looked as old as its last edit, and the next
    // purge deleted it.
    let origin = origin_path(&trash, &slot);
    fs::write(&origin, rel.to_string_lossy().as_bytes())?;
    if let Err(err) = fs::rename(note_path, &dest) {
        let _ = fs::remove_file(&origin);
        return Err(err);
    }
    // Sidecars are keyed by stem alone. While another note in the vault
    // has the same name they may be its, so they stay where they are.
    if !stem_in_vault(vault_root, stem) {
        move_if_present(
            &audio_path(vault_root, note_path),
            &trash.join(format!("{slot}.wav")),
        )?;
        move_if_present(
            &transcript_path(vault_root, note_path),
            &trash.join(format!("{slot}.txt")),
        )?;
    }
    Ok(dest)
}

/// Like `move_if_present`, but never replaces a file already at `to`:
/// then the source stays where it is.
fn move_unless_taken(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Ok(());
    }
    move_if_present(from, to)
}

/// Moves a trashed note and its sidecars back. `trashed` is the path inside
/// the trash or just its file name. Returns the restored note path.
pub fn restore_note(vault_root: &Path, trashed: &Path) -> io::Result<PathBuf> {
    let trash = trash_dir(vault_root);
    let name = trashed
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let src = trash.join(name);
    if !src.exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "not in trash"));
    }
    let stem = stem_of(&src)?.to_string();
    let origin = origin_path(&trash, &stem);
    // The sidecar lives in the vault, so treat it as data: only a plain
    // relative path inside the vault is honoured; anything else restores to
    // the root rather than letting a planted sidecar write elsewhere.
    let fallback = PathBuf::from(format!("{stem}.md"));
    let rel = fs::read_to_string(&origin)
        .map(|s| PathBuf::from(s.trim()))
        .ok()
        .filter(|rel| is_plain_relative(rel))
        .unwrap_or(fallback);
    let dest = vault_root.join(rel);
    if dest.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", dest.display()),
        ));
    }
    move_if_present(&src, &dest)?;
    move_unless_taken(
        &trash.join(format!("{stem}.wav")),
        &audio_path(vault_root, &dest),
    )?;
    move_unless_taken(
        &trash.join(format!("{stem}.txt")),
        &transcript_path(vault_root, &dest),
    )?;
    let _ = fs::remove_file(origin);
    Ok(dest)
}

/// The newest trashed copy of the note that lived at `note_path`, found by
/// its origin. A transcript that finishes after its note was trashed lands
/// there, so Undo brings the words back with it.
pub fn find_trashed(vault_root: &Path, note_path: &Path) -> Option<PathBuf> {
    let rel = crate::paths::vault_relative(vault_root, note_path)?;
    let trash = trash_dir(vault_root);
    list_trashed(vault_root).ok()?.into_iter().find_map(|t| {
        let slot = note_stem(&t.path)?;
        let origin = fs::read_to_string(origin_path(&trash, slot)).ok()?;
        (Path::new(origin.trim()) == rel).then_some(t.path)
    })
}

/// Trashed notes, most recently trashed first.
pub fn list_trashed(vault_root: &Path) -> io::Result<Vec<TrashedNote>> {
    let trash = trash_dir(vault_root);
    let entries = match fs::read_dir(&trash) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = note_stem(&path).map(str::to_string) else {
            continue;
        };
        let body = crate::vault::read_lossy(&path);
        out.push(TrashedNote {
            trashed_at: trashed_at(&trash, &stem),
            title: title_from_markdown(&body),
            path,
        });
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.trashed_at));
    Ok(out)
}

/// When the note was trashed: its origin file's time. A note without one
/// (an older trash, a file dropped in by hand) counts as trashed just now,
/// never as old as its last edit.
fn trashed_at(trash: &Path, stem: &str) -> SystemTime {
    fs::metadata(origin_path(trash, stem))
        .and_then(|m| m.modified())
        .unwrap_or_else(|_| SystemTime::now())
}

/// Gives every trashed note without an origin file an empty one, so its 30
/// days start now. Restore puts such a note in the vault root.
fn start_clock_for_strays(trash: &Path) {
    let Ok(entries) = fs::read_dir(trash) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        if let Some(stem) = note_stem(&path) {
            let origin = origin_path(trash, stem);
            if !origin.exists() {
                let _ = fs::write(origin, "");
            }
        }
    }
}

/// Backdates when a trashed note was trashed. Used by tests and tooling.
pub fn set_trashed_at(trashed: &Path, when: SystemTime) -> io::Result<()> {
    let trash = trashed.parent().unwrap_or(Path::new("."));
    let stem = stem_of(trashed)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .open(origin_path(trash, stem))?;
    file.set_modified(when)
}

fn remove_entry(trash: &Path, stem: &str) -> io::Result<()> {
    for ext in ["md", "wav", "txt", "origin"] {
        match fs::remove_file(trash.join(format!("{stem}.{ext}"))) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Sidecars left in the trash with no trashed note: a restore that found a
/// recording or transcript already in place leaves its copy here. Removed
/// once older than `older_than` (or all of them for `Duration::ZERO`).
fn sweep_leftovers(trash: &Path, older_than: Duration, now: SystemTime) -> io::Result<()> {
    let entries = match fs::read_dir(trash) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_sidecar = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("wav" | "txt" | "origin")
        );
        let Some(slot) = note_stem(&path) else {
            continue;
        };
        if !is_sidecar || trash.join(format!("{slot}.md")).exists() {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| now.duration_since(t).unwrap_or(Duration::ZERO))
            .unwrap_or(Duration::MAX);
        if age >= older_than {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Removes trashed notes older than `older_than`. Returns how many were removed.
pub fn purge_trash(vault_root: &Path, older_than: Duration, now: SystemTime) -> io::Result<usize> {
    let trash = trash_dir(vault_root);
    sweep_leftovers(&trash, older_than, now)?;
    start_clock_for_strays(&trash);
    let mut removed = 0;
    for note in list_trashed(vault_root)? {
        let age = now
            .duration_since(note.trashed_at)
            .unwrap_or(Duration::ZERO);
        // Zero means "empty the trash": everything goes, whatever its age.
        if age > older_than || older_than.is_zero() {
            if let Some(stem) = note_stem(&note.path) {
                remove_entry(&trash, stem)?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Removes a trashed note and its sidecars for good. `trashed` is a path in the
/// trash or a bare file name.
pub fn delete_forever(vault_root: &Path, trashed: &Path) -> io::Result<()> {
    let trash = trash_dir(vault_root);
    let name = trashed
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let md = trash.join(name);
    if !md.exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "not in trash"));
    }
    let stem = stem_of(&md)?.to_string();
    remove_entry(&trash, &stem)
}

/// How long a first Delete Forever press stays armed for the second press.
pub const DELETE_FOREVER_ARM_WINDOW: Duration = Duration::from_secs(2);

/// True when a press should delete: an earlier press armed it within the window.
pub fn delete_forever_press(armed_at: Option<SystemTime>, now: SystemTime) -> bool {
    matches!(armed_at, Some(t) if now.duration_since(t).unwrap_or(Duration::MAX) <= DELETE_FOREVER_ARM_WINDOW)
}

/// Removes every trashed note. Returns how many were removed.
pub fn empty_trash(vault_root: &Path) -> io::Result<usize> {
    let trash = trash_dir(vault_root);
    sweep_leftovers(&trash, Duration::ZERO, SystemTime::now())?;
    let mut removed = 0;
    for note in list_trashed(vault_root)? {
        if let Some(stem) = note_stem(&note.path) {
            remove_entry(&trash, stem)?;
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    /// A trashed note whose origin file is gone is not as old as its
    /// last edit; its 30 days start when the purge first sees it.
    #[test]
    fn a_trashed_note_without_its_origin_is_not_purged_by_its_edit_time() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let note = root.join("old.md");
        fs::write(&note, "# Old\n").unwrap();
        let two_months = Duration::from_secs(60 * 24 * 3600);
        fs::File::options()
            .write(true)
            .open(&note)
            .unwrap()
            .set_modified(SystemTime::now() - two_months)
            .unwrap();
        let trashed = trash_note(root, &note).unwrap();
        fs::remove_file(origin_path(&trash_dir(root), "old")).unwrap();

        let month = Duration::from_secs(30 * 24 * 3600);
        assert_eq!(purge_trash(root, month, SystemTime::now()).unwrap(), 0);
        assert!(trashed.exists());
        // The clock started: an origin exists now, and it is honoured later.
        assert!(origin_path(&trash_dir(root), "old").exists());
        assert_eq!(
            purge_trash(root, month, SystemTime::now() + month + month).unwrap(),
            1
        );
        assert!(!trashed.exists());
    }

    #[test]
    fn the_origin_is_written_before_the_note_moves_and_removed_if_it_cannot() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // A note that is not there: the rename fails, and no origin is left.
        fs::create_dir_all(root.join("work")).unwrap();
        let missing = root.join("work").join("gone.md");
        assert!(trash_note(root, &missing).is_err());
        assert!(!origin_path(&trash_dir(root), "gone").exists());
        // The normal case still records the folder.
        let note = root.join("work").join("n.md");
        fs::write(&note, "x").unwrap();
        trash_note(root, &note).unwrap();
        assert_eq!(
            fs::read_to_string(origin_path(&trash_dir(root), "n")).unwrap(),
            "work/n.md"
        );
    }

    #[test]
    fn emptying_the_trash_removes_a_note_without_an_origin_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let note = root.join("n.md");
        fs::write(&note, "x").unwrap();
        let trashed = trash_note(root, &note).unwrap();
        fs::remove_file(origin_path(&trash_dir(root), "n")).unwrap();
        assert_eq!(
            purge_trash(root, Duration::ZERO, SystemTime::now()).unwrap(),
            1
        );
        assert!(!trashed.exists());
    }

    use super::*;
    use crate::recorder::audio_path;
    use crate::transcribe::transcript_path;
    use std::time::{Duration, SystemTime};

    fn vault() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn write(path: &std::path::Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn trash_moves_note_into_dot_trash() {
        let dir = vault();
        let note = dir.path().join("2026-09-26-120000-abcd.md");
        write(&note, "# Hi\n");
        let trashed = trash_note(dir.path(), &note).unwrap();
        assert!(!note.exists());
        assert_eq!(
            trashed,
            trash_dir(dir.path()).join("2026-09-26-120000-abcd.md")
        );
        assert_eq!(std::fs::read_to_string(&trashed).unwrap(), "# Hi\n");
    }

    #[test]
    fn trash_moves_audio_and_transcript_sidecars() {
        let dir = vault();
        let note = dir.path().join("2026-09-26-120000-abcd.md");
        write(&note, "# Hi\n");
        write(&audio_path(dir.path(), &note), "wav");
        write(&transcript_path(dir.path(), &note), "spoken");
        trash_note(dir.path(), &note).unwrap();
        assert!(!audio_path(dir.path(), &note).exists());
        assert!(!transcript_path(dir.path(), &note).exists());
        let t = trash_dir(dir.path());
        assert_eq!(
            std::fs::read_to_string(t.join("2026-09-26-120000-abcd.wav")).unwrap(),
            "wav"
        );
        assert_eq!(
            std::fs::read_to_string(t.join("2026-09-26-120000-abcd.txt")).unwrap(),
            "spoken"
        );
    }

    #[test]
    fn trash_without_sidecars_is_fine() {
        let dir = vault();
        let note = dir.path().join("a.md");
        write(&note, "x");
        trash_note(dir.path(), &note).unwrap();
        assert!(trash_dir(dir.path()).join("a.md").exists());
    }

    #[test]
    fn restore_puts_note_and_sidecars_back() {
        let dir = vault();
        let note = dir.path().join("2026-09-26-120000-abcd.md");
        write(&note, "# Hi\n");
        write(&audio_path(dir.path(), &note), "wav");
        let trashed = trash_note(dir.path(), &note).unwrap();
        let restored = restore_note(dir.path(), &trashed).unwrap();
        assert_eq!(restored, note);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "# Hi\n");
        assert_eq!(
            std::fs::read_to_string(audio_path(dir.path(), &note)).unwrap(),
            "wav"
        );
        assert!(!trashed.exists());
        assert!(list_trashed(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn restore_returns_a_note_in_a_subfolder_to_that_subfolder() {
        let dir = vault();
        let note = dir.path().join("work").join("n.md");
        write(&note, "# In work\n");
        let trashed = trash_note(dir.path(), &note).unwrap();
        assert!(!note.exists());
        let restored = restore_note(dir.path(), &trashed).unwrap();
        assert_eq!(restored, note);
        assert!(note.exists());
    }

    #[test]
    fn restore_accepts_a_bare_file_name() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "x");
        trash_note(dir.path(), &note).unwrap();
        let restored = restore_note(dir.path(), std::path::Path::new("n.md")).unwrap();
        assert_eq!(restored, note);
    }

    #[test]
    fn restore_ignores_origin_that_escapes_the_vault() {
        let dir = vault();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim.txt");
        std::fs::write(&victim, "untouched").unwrap();
        let note = dir.path().join("n.md");
        write(&note, "planted");
        trash_note(dir.path(), &note).unwrap();
        for bad in [
            victim.to_string_lossy().into_owned(),
            "../../../".to_string() + &victim.to_string_lossy(),
        ] {
            std::fs::write(trash_dir(dir.path()).join("n.origin"), &bad).unwrap();
            let restored = restore_note(dir.path(), std::path::Path::new("n.md")).unwrap();
            assert_eq!(
                restored, note,
                "origin {bad:?} must fall back to the vault root"
            );
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
            trash_note(dir.path(), &note).unwrap();
        }
    }

    #[test]
    fn restore_of_unknown_name_is_not_found() {
        let dir = vault();
        let err = restore_note(dir.path(), std::path::Path::new("nope.md")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn list_trashed_is_newest_first_with_titles() {
        let dir = vault();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        write(&a, "# First\n");
        write(&b, "# Second\n");
        let ta = trash_note(dir.path(), &a).unwrap();
        set_trashed_at(&ta, SystemTime::now() - Duration::from_secs(3600)).unwrap();
        trash_note(dir.path(), &b).unwrap();
        let listed = list_trashed(dir.path()).unwrap();
        let titles: Vec<&str> = listed.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["Second", "First"]);
        assert_eq!(listed[0].path, trash_dir(dir.path()).join("b.md"));
    }

    #[test]
    fn list_trashed_ignores_sidecars() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "# N\n");
        write(&audio_path(dir.path(), &note), "wav");
        trash_note(dir.path(), &note).unwrap();
        assert_eq!(list_trashed(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn list_trashed_with_no_trash_dir_is_empty() {
        let dir = vault();
        assert!(list_trashed(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn purge_removes_only_old_entries_and_their_sidecars() {
        let dir = vault();
        let old = dir.path().join("old.md");
        let new = dir.path().join("new.md");
        write(&old, "# Old\n");
        write(&audio_path(dir.path(), &old), "wav");
        write(&new, "# New\n");
        let t_old = trash_note(dir.path(), &old).unwrap();
        trash_note(dir.path(), &new).unwrap();
        let now = SystemTime::now();
        set_trashed_at(&t_old, now - Duration::from_secs(31 * 86_400)).unwrap();
        let removed = purge_trash(dir.path(), Duration::from_secs(30 * 86_400), now).unwrap();
        assert_eq!(removed, 1);
        assert!(!t_old.exists());
        assert!(!trash_dir(dir.path()).join("old.wav").exists());
        assert!(trash_dir(dir.path()).join("new.md").exists());
    }

    #[test]
    fn empty_trash_removes_everything() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "# N\n");
        write(&transcript_path(dir.path(), &note), "t");
        trash_note(dir.path(), &note).unwrap();
        let removed = empty_trash(dir.path()).unwrap();
        assert_eq!(removed, 1);
        assert!(list_trashed(dir.path()).unwrap().is_empty());
        assert!(!trash_dir(dir.path()).join("n.txt").exists());
    }

    #[test]
    fn delete_forever_removes_the_note_and_its_sidecars() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "# N\n");
        write(&audio_path(dir.path(), &note), "wav");
        let t = trash_note(dir.path(), &note).unwrap();
        delete_forever(dir.path(), &t).unwrap();
        let td = trash_dir(dir.path());
        assert!(!td.join("n.md").exists());
        assert!(!td.join("n.wav").exists());
        assert!(!td.join("n.origin").exists());
        assert!(list_trashed(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn delete_forever_accepts_a_bare_name_and_reports_missing() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "x");
        trash_note(dir.path(), &note).unwrap();
        delete_forever(dir.path(), std::path::Path::new("n.md")).unwrap();
        let err = delete_forever(dir.path(), std::path::Path::new("n.md")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn restore_recreates_a_missing_origin_folder() {
        let dir = vault();
        let note = dir.path().join("work").join("n.md");
        write(&note, "x");
        let t = trash_note(dir.path(), &note).unwrap();
        std::fs::remove_dir(dir.path().join("work")).unwrap();
        let restored = restore_note(dir.path(), &t).unwrap();
        assert_eq!(restored, note);
        assert!(note.exists());
    }

    #[test]
    fn second_press_within_two_seconds_deletes() {
        let now = SystemTime::now();
        assert!(delete_forever_press(
            Some(now - Duration::from_secs(1)),
            now
        ));
        assert!(!delete_forever_press(
            Some(now - Duration::from_secs(3)),
            now
        ));
        assert!(!delete_forever_press(None, now));
    }

    #[test]
    fn trashing_the_same_name_twice_keeps_the_newest() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "one");
        let trashed = trash_note(dir.path(), &note).unwrap();
        restore_note(dir.path(), &trashed).unwrap();
        write(&note, "two");
        trash_note(dir.path(), &note).unwrap();
        assert_eq!(list_trashed(dir.path()).unwrap().len(), 1);
        assert_eq!(
            std::fs::read_to_string(trash_dir(dir.path()).join("n.md")).unwrap(),
            "two"
        );
    }

    #[test]
    fn same_name_from_two_folders_keeps_both_trashed_copies() {
        let dir = vault();
        let root_note = dir.path().join("n.md");
        let work_note = dir.path().join("work/n.md");
        write(&root_note, "root");
        write(&work_note, "work");
        let first = trash_note(dir.path(), &root_note).unwrap();
        let second = trash_note(dir.path(), &work_note).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "root");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "work");
        assert_eq!(list_trashed(dir.path()).unwrap().len(), 2);
        assert_eq!(restore_note(dir.path(), &second).unwrap(), work_note);
        assert_eq!(restore_note(dir.path(), &first).unwrap(), root_note);
        assert_eq!(std::fs::read_to_string(&work_note).unwrap(), "work");
    }

    #[test]
    fn trash_leaves_sidecars_another_note_may_own() {
        let dir = vault();
        let root_note = dir.path().join("n.md");
        let work_note = dir.path().join("work/n.md");
        write(&root_note, "root");
        write(&work_note, "work");
        let wav = audio_path(dir.path(), &root_note);
        write(&wav, "audio");
        trash_note(dir.path(), &work_note).unwrap();
        assert_eq!(std::fs::read_to_string(&wav).unwrap(), "audio");
    }

    #[test]
    fn restore_never_overwrites_a_live_note() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "old");
        let trashed = trash_note(dir.path(), &note).unwrap();
        write(&note, "new");
        let err = restore_note(dir.path(), &trashed).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "new");
        assert!(trashed.exists());
    }

    #[cfg(unix)]
    #[test]
    fn subfolder_origin_survives_a_symlinked_vault_root() {
        let dir = vault();
        let real = dir.path().join("real");
        write(&real.join("work/n.md"), "body");
        let link = dir.path().join("Notes");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // The CLI hands over a canonical note path; the vault root is the link.
        let canonical = real.join("work/n.md").canonicalize().unwrap();
        let trashed = trash_note(&link, &canonical).unwrap();
        assert_eq!(
            restore_note(&link, &trashed).unwrap(),
            link.join("work/n.md")
        );
    }

    #[test]
    fn find_trashed_follows_the_origin_to_the_newest_copy() {
        let dir = vault();
        let note = dir.path().join("work/n.md");
        write(&note, "old");
        let older = trash_note(dir.path(), &note).unwrap();
        set_trashed_at(&older, SystemTime::now() - Duration::from_secs(60)).unwrap();
        write(&note, "new");
        let newer = trash_note(dir.path(), &note).unwrap();
        assert_eq!(find_trashed(dir.path(), &note), Some(newer));
        assert_eq!(find_trashed(dir.path(), &dir.path().join("n.md")), None);
    }

    #[test]
    fn empty_trash_also_removes_a_recording_a_restore_left_behind() {
        let dir = vault();
        let note = dir.path().join("n.md");
        write(&note, "x");
        let wav = audio_path(dir.path(), &note);
        write(&wav, "trashed audio");
        let trashed = trash_note(dir.path(), &note).unwrap();
        write(&wav, "audio already back");
        restore_note(dir.path(), &trashed).unwrap();
        assert!(trash_dir(dir.path()).join("n.wav").exists());
        empty_trash(dir.path()).unwrap();
        assert!(!trash_dir(dir.path()).join("n.wav").exists());
        assert_eq!(std::fs::read_to_string(&wav).unwrap(), "audio already back");
    }
}
