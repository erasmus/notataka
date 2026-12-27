//! Folders are first-level directories of the vault. Nothing else.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Note;

pub const FOLDER_NAME_HINT: &str = "Use a plain name without / or a leading dot";
const FOLDER_NAME_MAX: usize = 64;
/// Where a note outside every folder is.
pub const NO_FOLDER_LABEL: &str = "No folder";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderNameError {
    Empty,
    Slash,
    LeadingDot,
    TooLong,
}

/// First-level directories of the vault, hidden ones skipped, sorted case-insensitively.
pub fn list_folders(vault_root: &Path) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(vault_root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // A real directory only. A symlink to one is not a folder here: the
        // note listing does not follow it either (no loops, no wandering out
        // of the vault), so it would show as a folder that is always empty.
        if name.starts_with('.') || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        out.push(name);
    }
    out.sort_by_key(|n| n.to_lowercase());
    Ok(out)
}

/// The first-level directory a note lives under, `None` for the root or outside the vault.
pub fn folder_of(vault_root: &Path, note_path: &Path) -> Option<String> {
    let rel = note_path.strip_prefix(vault_root).ok()?;
    let mut parts = rel.components();
    let first = parts.next()?;
    parts.next()?; // at least one more component: the file itself
    Some(first.as_os_str().to_string_lossy().into_owned())
}

pub fn validate_folder_name(name: &str) -> Result<String, FolderNameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(FolderNameError::Empty);
    }
    if name.contains('/') {
        return Err(FolderNameError::Slash);
    }
    if name.starts_with('.') {
        return Err(FolderNameError::LeadingDot);
    }
    if name.chars().count() > FOLDER_NAME_MAX {
        return Err(FolderNameError::TooLong);
    }
    Ok(name.to_string())
}

fn folder_dir(vault_root: &Path, folder: Option<&str>) -> io::Result<PathBuf> {
    match folder {
        Some(f) => {
            let f = validate_folder_name(f)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, FOLDER_NAME_HINT))?;
            Ok(vault_root.join(f))
        }
        None => Ok(vault_root.to_path_buf()),
    }
}

/// Moves a note into `folder` (or the root for `None`), creating the directory.
/// Keeps the file name. Returns the new path. Moving to the current folder is a no-op.
pub fn move_note(vault_root: &Path, note_path: &Path, folder: Option<&str>) -> io::Result<PathBuf> {
    let name = note_path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "note path has no file name"))?;
    let dest = folder_dir(vault_root, folder)?.join(name);
    move_note_to(vault_root, note_path, &dest)?;
    Ok(dest)
}

/// Moves a note to exactly `dest`, creating its directory. Never replaces a
/// file that is already there.
pub fn move_note_to(vault_root: &Path, note_path: &Path, dest: &Path) -> io::Result<()> {
    if dest == note_path {
        return Ok(());
    }
    if dest.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a note with the same file name is already there",
        ));
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::rename(note_path, dest)?;
    // Best effort: inside Notataka a stale prefix still resolves by stem.
    if let Ok(body) = fs::read_to_string(dest) {
        let relinked = crate::process::relink_transcript(&body, vault_root, dest);
        if relinked != body {
            let _ = crate::vault::write_atomic(dest, &relinked);
        }
    }
    Ok(())
}

/// The folder called `name`, whatever its capitals.
pub fn find_folder<'a>(folders: &'a [String], name: &str) -> Option<&'a str> {
    let name = name.trim();
    folders
        .iter()
        .find(|f| *f == name)
        .or_else(|| {
            let lower = name.to_lowercase();
            folders.iter().find(|f| f.to_lowercase() == lower)
        })
        .map(String::as_str)
}

/// Makes an empty folder, or finds the one that has the name already.
/// Returns its name and whether it is new.
pub fn create_folder(vault_root: &Path, name: &str) -> io::Result<(String, bool)> {
    if let Some(found) = find_folder(&list_folders(vault_root)?, name) {
        return Ok((found.to_string(), false));
    }
    let name = validate_folder_name(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, FOLDER_NAME_HINT))?;
    fs::create_dir_all(vault_root.join(&name))?;
    Ok((name, true))
}

/// A row of the move picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveChoice {
    /// Out of every folder, into the vault root.
    NoFolder,
    Folder(String),
    /// Make this folder and move there.
    Create(String),
    /// Ask for a name first.
    AskName,
}

/// What the move picker offers for the text typed so far. A folder with
/// exactly that name comes first; a name no folder has can be created.
pub fn move_choices(folders: &[String], typed: &str) -> Vec<MoveChoice> {
    let typed = typed.trim();
    let mut out = Vec::new();
    if typed.is_empty() {
        out.push(MoveChoice::NoFolder);
        out.extend(folders.iter().cloned().map(MoveChoice::Folder));
        out.push(MoveChoice::AskName);
        return out;
    }
    let lower = typed.to_lowercase();
    let exact = find_folder(folders, typed);
    out.extend(exact.map(|f| MoveChoice::Folder(f.to_string())));
    out.extend(
        folders
            .iter()
            .filter(|f| Some(f.as_str()) != exact && f.to_lowercase().contains(&lower))
            .cloned()
            .map(MoveChoice::Folder),
    );
    if NO_FOLDER_LABEL.to_lowercase().contains(&lower) {
        out.push(MoveChoice::NoFolder);
    }
    if exact.is_none() {
        out.extend(validate_folder_name(typed).ok().map(MoveChoice::Create));
    }
    out
}

/// What the naming field offers: the folder that has the name, else a new one.
pub fn name_choices(folders: &[String], typed: &str) -> Vec<MoveChoice> {
    match find_folder(folders, typed) {
        Some(found) => vec![MoveChoice::Folder(found.to_string())],
        None => validate_folder_name(typed)
            .ok()
            .map(MoveChoice::Create)
            .into_iter()
            .collect(),
    }
}

/// Where `note_path` would live in `folder`, creating the directory but not
/// moving anything. For a note that is not on disk yet.
pub fn planned_path(
    vault_root: &Path,
    note_path: &Path,
    folder: Option<&str>,
) -> io::Result<PathBuf> {
    let name = note_path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "note path has no file name"))?;
    let dir = ensure_folder_dir(vault_root, folder)?;
    Ok(dir.join(name))
}

/// Directory for new notes in `folder`, created if missing.
pub(crate) fn ensure_folder_dir(vault_root: &Path, folder: Option<&str>) -> io::Result<PathBuf> {
    let dir = folder_dir(vault_root, folder)?;
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Where a list of notes comes from: the whole vault, one folder, the stored
/// transcripts, or the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Top,
    Folder(String),
    Transcripts,
    Trash,
}

pub fn in_location(note: &Note, location: &Location) -> bool {
    match location {
        Location::Top => true,
        Location::Folder(name) => note.folder.as_deref() == Some(name.as_str()),
        Location::Transcripts | Location::Trash => false,
    }
}

/// The one name for the trash as a place, in the app and the docs.
pub const TRASH_LABEL: &str = "Trash";

pub fn busy_left_message(count: usize) -> String {
    if count == 1 {
        "1 note is busy and was left".to_string()
    } else {
        format!("{count} notes are busy and were left")
    }
}

pub fn selection_message(count: usize) -> String {
    format!("{count} selected")
}

pub fn trash_message(count: usize, title: &str) -> String {
    if count == 1 {
        format!("Moved \u{201c}{title}\u{201d} to trash")
    } else {
        format!("Moved {count} notes to trash")
    }
}

/// Undo pill text after a move to `folder` (`None` is the vault root), with
/// the notes that were busy and stayed.
pub fn move_message(moved: usize, title: &str, folder: Option<&str>, busy: usize) -> String {
    if moved == 0 {
        return busy_left_message(busy);
    }
    let what = if moved == 1 {
        format!("\u{201c}{title}\u{201d}")
    } else {
        format!("{moved} notes")
    };
    let mut message = match folder {
        Some(folder) => format!("Moved {what} to {folder}"),
        None => format!("Moved {what} out of the folder"),
    };
    if busy > 0 {
        message = format!("{message} \u{b7} {}", busy_left_message(busy));
    }
    message
}

/// Nothing to move: the notes are where they were asked to go.
pub fn already_there_message(count: usize, folder: Option<&str>) -> String {
    let what = if count == 1 {
        "That note is"
    } else {
        "Those notes are"
    };
    match folder {
        Some(folder) => format!("{what} in {folder} already"),
        None => format!("{what} not in a folder"),
    }
}

/// The action that puts `count` selected notes in a folder of their own.
pub fn new_folder_with_message(count: usize) -> String {
    // The ellipsis: a name is asked for next.
    if count == 1 {
        "New folder with this note\u{2026}".to_string()
    } else {
        format!("New folder with {count} notes\u{2026}")
    }
}

/// Undo pill text after trashing from the Library, where busy notes are skipped.
pub fn library_trash_message(trashed: usize, first_title: &str, busy: usize) -> String {
    match (trashed, busy) {
        // Nothing went and nothing was busy: the move itself failed.
        (0, 0) => "Could not move to trash".to_string(),
        (0, _) => busy_left_message(busy),
        (_, 0) => trash_message(trashed, first_title),
        _ => format!(
            "{} \u{b7} {}",
            trash_message(trashed, first_title),
            busy_left_message(busy)
        ),
    }
}

/// What the Library's search field searches, which is the place shown and
/// not always "all notes".
pub fn search_placeholder(location: &Location) -> String {
    match location {
        Location::Top => "Search all notes".to_string(),
        Location::Folder(name) => format!("Search in {name}"),
        Location::Transcripts => "Search transcripts".to_string(),
        Location::Trash => "Search the trash".to_string(),
    }
}

pub fn empty_folder_message(name: &str) -> String {
    format!("Nothing in {name} yet.\nCtrl+N starts a note here")
}

/// The top level with no notes in it. Both keys, as `Super+N` is only there
/// when setup could add it.
pub fn empty_library_message() -> &'static str {
    "No notes yet.\nCtrl+N starts one here, Super+N from anywhere"
}

#[cfg(test)]
mod tests {
    /// Folders and notes are listed by the same rule.
    #[test]
    fn a_symlinked_directory_is_not_listed_as_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Real")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("Linked")).unwrap();
        assert_eq!(list_folders(dir.path()).unwrap(), vec!["Real".to_string()]);
    }

    use super::*;
    use crate::Note;
    use std::path::PathBuf;
    use std::time::SystemTime;

    fn vault() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn write(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn note(path: &str, folder: Option<&str>) -> Note {
        Note {
            path: PathBuf::from(path),
            title: "t".into(),
            modified: SystemTime::UNIX_EPOCH,
            raw: false,
            snippet: String::new(),
            preview: String::new(),
            folder: folder.map(str::to_string),
        }
    }

    #[test]
    fn list_folders_is_first_level_sorted_case_insensitively_without_hidden() {
        let dir = vault();
        for d in ["work", "Personal", ".audio", ".trash", "archive/2025"] {
            std::fs::create_dir_all(dir.path().join(d)).unwrap();
        }
        write(&dir.path().join("root.md"), "x");
        assert_eq!(
            list_folders(dir.path()).unwrap(),
            vec![
                "archive".to_string(),
                "Personal".to_string(),
                "work".to_string()
            ]
        );
    }

    #[test]
    fn list_folders_of_empty_vault_is_empty() {
        let dir = vault();
        assert!(list_folders(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn folder_of_is_the_first_level_ancestor() {
        let root = Path::new("/v");
        assert_eq!(folder_of(root, Path::new("/v/a.md")), None);
        assert_eq!(
            folder_of(root, Path::new("/v/work/a.md")),
            Some("work".into())
        );
        assert_eq!(
            folder_of(root, Path::new("/v/work/deep/a.md")),
            Some("work".into())
        );
        assert_eq!(folder_of(root, Path::new("/elsewhere/a.md")), None);
    }

    #[test]
    fn folder_names_are_validated() {
        assert_eq!(validate_folder_name("  work "), Ok("work".to_string()));
        assert_eq!(validate_folder_name(""), Err(FolderNameError::Empty));
        assert_eq!(validate_folder_name("   "), Err(FolderNameError::Empty));
        assert_eq!(validate_folder_name("a/b"), Err(FolderNameError::Slash));
        assert_eq!(
            validate_folder_name(".hidden"),
            Err(FolderNameError::LeadingDot)
        );
        assert_eq!(validate_folder_name(".."), Err(FolderNameError::LeadingDot));
        assert_eq!(validate_folder_name(&"x".repeat(64)), Ok("x".repeat(64)));
        assert_eq!(
            validate_folder_name(&"x".repeat(65)),
            Err(FolderNameError::TooLong)
        );
    }

    #[test]
    fn move_note_creates_the_folder_and_keeps_the_file_name() {
        let dir = vault();
        let src = dir.path().join("2026-09-27-100000-abcd.md");
        write(&src, "# T\n");
        let dest = move_note(dir.path(), &src, Some("work")).unwrap();
        assert_eq!(
            dest,
            dir.path().join("work").join("2026-09-27-100000-abcd.md")
        );
        assert!(!src.exists());
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "# T\n");
    }

    #[test]
    fn move_note_to_root_and_same_folder() {
        let dir = vault();
        let src = dir.path().join("work").join("n.md");
        write(&src, "x");
        let same = move_note(dir.path(), &src, Some("work")).unwrap();
        assert_eq!(same, src);
        let root = move_note(dir.path(), &src, None).unwrap();
        assert_eq!(root, dir.path().join("n.md"));
        assert!(root.exists());
    }

    #[test]
    fn planned_path_creates_the_folder_without_touching_the_note() {
        let dir = vault();
        let src = dir.path().join("n.md"); // never written: a note not yet on disk
        let dest = planned_path(dir.path(), &src, Some("work")).unwrap();
        assert_eq!(dest, dir.path().join("work").join("n.md"));
        assert!(dir.path().join("work").is_dir());
        assert!(!dest.exists());
        assert_eq!(planned_path(dir.path(), &src, None).unwrap(), src);
        assert!(planned_path(dir.path(), &src, Some("a/b")).is_err());
    }

    #[test]
    fn move_note_rejects_a_bad_folder_name() {
        let dir = vault();
        let src = dir.path().join("n.md");
        write(&src, "x");
        let err = move_note(dir.path(), &src, Some("a/b")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(src.exists());
    }

    #[test]
    fn a_move_never_replaces_a_note_with_the_same_file_name() {
        let dir = vault();
        let src = dir.path().join("todo.md");
        let other = dir.path().join("work").join("todo.md");
        write(&src, "mine");
        write(&other, "theirs");
        let err = move_note(dir.path(), &src, Some("work")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&src).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");
    }

    #[test]
    fn move_note_to_puts_a_deep_note_back_where_it_was() {
        let dir = vault();
        let src = dir.path().join("work").join("2025").join("n.md");
        write(&src, "x");
        let dest = move_note(dir.path(), &src, Some("ideas")).unwrap();
        move_note_to(dir.path(), &dest, &src).unwrap();
        assert!(src.exists() && !dest.exists());
    }

    #[test]
    fn create_folder_makes_it_once_whatever_the_capitals() {
        let dir = vault();
        let made = create_folder(dir.path(), " Recipes ").unwrap();
        assert_eq!(made, ("Recipes".to_string(), true));
        assert!(dir.path().join("Recipes").is_dir());
        let again = create_folder(dir.path(), "recipes").unwrap();
        assert_eq!(again, ("Recipes".to_string(), false));
        assert_eq!(list_folders(dir.path()).unwrap().len(), 1);
        for bad in ["", "a/b", ".hidden"] {
            assert!(create_folder(dir.path(), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_move_picker_offers_folders_then_a_new_one() {
        use MoveChoice::*;
        let folders = ["homework".to_string(), "Work".to_string()];
        let f = |n: &str| Folder(n.to_string());
        assert_eq!(
            move_choices(&folders, " "),
            vec![NoFolder, f("homework"), f("Work"), AskName]
        );
        // The exact name first, and nothing to create.
        assert_eq!(
            move_choices(&folders, "work"),
            vec![f("Work"), f("homework")]
        );
        assert_eq!(
            move_choices(&folders, "wor"),
            vec![f("homework"), f("Work"), Create("wor".into())]
        );
        assert_eq!(
            move_choices(&folders, "recipes"),
            vec![Create("recipes".into())]
        );
        assert_eq!(
            move_choices(&folders, "no f"),
            vec![NoFolder, Create("no f".into())]
        );
        assert_eq!(move_choices(&folders, "a/b"), vec![]);
    }

    #[test]
    fn the_naming_field_offers_one_folder() {
        use MoveChoice::*;
        let folders = ["Work".to_string()];
        assert_eq!(name_choices(&folders, ""), vec![]);
        assert_eq!(name_choices(&folders, "work"), vec![Folder("Work".into())]);
        assert_eq!(name_choices(&folders, "wor"), vec![Create("wor".into())]);
    }

    #[test]
    fn move_messages() {
        assert_eq!(
            move_message(1, "Kitchen", Some("home"), 0),
            "Moved \u{201c}Kitchen\u{201d} to home"
        );
        assert_eq!(
            move_message(3, "Kitchen", None, 1),
            "Moved 3 notes out of the folder \u{b7} 1 note is busy and was left"
        );
        assert_eq!(
            move_message(0, "", Some("home"), 2),
            "2 notes are busy and were left"
        );
        assert_eq!(
            new_folder_with_message(1),
            "New folder with this note\u{2026}"
        );
        assert_eq!(
            new_folder_with_message(3),
            "New folder with 3 notes\u{2026}"
        );
    }

    #[test]
    fn scope_filters_notes() {
        let root = note("/v/a.md", None);
        let work = note("/v/work/b.md", Some("work"));
        assert!(in_location(&root, &Location::Top));
        assert!(in_location(&work, &Location::Top));
        assert!(!in_location(&root, &Location::Folder("work".into())));
        assert!(in_location(&work, &Location::Folder("work".into())));
        assert!(!in_location(&work, &Location::Trash));
    }

    #[test]
    fn transcripts_and_trash_hold_no_vault_notes() {
        let n = note("a.md", Some("work"));
        assert!(!in_location(&n, &Location::Transcripts));
        assert!(!in_location(&n, &Location::Trash));
    }

    #[test]
    fn busy_left_message_counts() {
        assert_eq!(busy_left_message(1), "1 note is busy and was left");
        assert_eq!(busy_left_message(3), "3 notes are busy and were left");
    }

    #[test]
    fn library_trash_message_mentions_busy_notes_that_stayed() {
        assert_eq!(
            library_trash_message(1, "Kitchen", 0),
            "Moved \u{201c}Kitchen\u{201d} to trash"
        );
        assert_eq!(
            library_trash_message(3, "Kitchen", 0),
            "Moved 3 notes to trash"
        );
        assert_eq!(
            library_trash_message(2, "Kitchen", 1),
            "Moved 2 notes to trash \u{b7} 1 note is busy and was left"
        );
        assert_eq!(
            library_trash_message(0, "", 2),
            "2 notes are busy and were left"
        );
    }

    #[test]
    fn messages() {
        assert_eq!(selection_message(3), "3 selected");
        assert_eq!(
            trash_message(1, "Grocery"),
            "Moved \u{201c}Grocery\u{201d} to trash"
        );
        assert_eq!(trash_message(3, "Grocery"), "Moved 3 notes to trash");
        assert_eq!(
            empty_folder_message("work"),
            "Nothing in work yet.\nCtrl+N starts a note here"
        );
    }

    #[test]
    fn moving_a_processed_note_rewrites_the_link_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("s.md");
        std::fs::write(&src, "# T\n\nok\n\n[Transcript](.transcripts/s.txt)\n").unwrap();
        let dest = move_note(dir.path(), &src, Some("work")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&dest).unwrap(),
            "# T\n\nok\n\n[Transcript](../.transcripts/s.txt)\n"
        );
        let back = move_note(dir.path(), &dest, None).unwrap();
        assert!(std::fs::read_to_string(back)
            .unwrap()
            .ends_with("](.transcripts/s.txt)\n"));
    }

    #[test]
    fn moving_a_plain_note_does_not_rewrite_it() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("s.md");
        std::fs::write(&src, "# T\n\n[a](b)\n").unwrap();
        let dest = move_note(dir.path(), &src, Some("work")).unwrap();
        assert_eq!(std::fs::read_to_string(dest).unwrap(), "# T\n\n[a](b)\n");
    }

    #[test]
    fn a_trash_that_moved_nothing_and_skipped_nothing_says_it_failed() {
        assert_eq!(library_trash_message(0, "", 0), "Could not move to trash");
        assert_eq!(library_trash_message(0, "", 2), busy_left_message(2));
    }

    #[test]
    fn the_search_placeholder_names_the_place() {
        assert_eq!(search_placeholder(&Location::Top), "Search all notes");
        assert_eq!(
            search_placeholder(&Location::Folder("Work".into())),
            "Search in Work"
        );
        assert_eq!(
            search_placeholder(&Location::Transcripts),
            "Search transcripts"
        );
        assert_eq!(search_placeholder(&Location::Trash), "Search the trash");
    }
}
