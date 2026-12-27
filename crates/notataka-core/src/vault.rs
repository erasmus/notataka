use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use chrono::{DateTime, Utc};

use crate::note::Note;
use crate::title::title_from_markdown;

pub struct Vault {
    root: PathBuf,
    /// The notes of the last `list`, so the next one reads only the files
    /// that changed: every focus of the window lists the vault.
    listed: Mutex<HashMap<PathBuf, (Stamp, Note)>>,
}

/// What changes when a file's content does. The inode covers a save that
/// replaces the file, and ctime a write that puts mtime back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    inode: u64,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn of(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            inode: meta.ino(),
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

pub fn new_note_filename(now: DateTime<Utc>, rand4: u16) -> String {
    format!("{}-{:04x}.md", now.format("%Y-%m-%d-%H%M%S"), rand4)
}

/// True for a name `new_note_filename` produced: `YYYY-MM-DD-HHMMSS-xxxx.md`.
pub fn is_note_filename(name: &str) -> bool {
    let b = name.as_bytes();
    if b.len() != 25 || !name.ends_with(".md") {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| match i {
        4 | 7 | 10 | 17 => *c == b'-',
        18..=21 => c.is_ascii_hexdigit() && !c.is_ascii_uppercase(),
        22.. => true,
        _ => c.is_ascii_digit(),
    })
}

pub fn has_content(s: &str) -> bool {
    s.chars().any(|c| !c.is_whitespace())
}

pub fn should_persist_note(text: &str, recorded: bool) -> bool {
    recorded || has_content(text)
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        if !root.exists() {
            // A vault Notataka makes is the owner's only; one that already exists
            // (a synced folder, say) keeps the mode its owner gave it.
            create_private_dir(&root)?;
        }
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            listed: Mutex::default(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn create_note(&self) -> io::Result<Note> {
        self.create_note_in(None)
    }

    /// New note path inside `folder` (created if missing) or the root.
    pub fn create_note_in(&self, folder: Option<&str>) -> io::Result<Note> {
        self.create_note_in_with(folder, &mut random_u16)
    }

    pub fn create_note_with(&self, rand4: &mut dyn FnMut() -> u16) -> io::Result<Note> {
        self.create_note_in_with(None, rand4)
    }

    /// Picks a fresh path in `folder` (or the root); retries the suffix while
    /// the candidate already exists so two captures in one second cannot collide.
    /// Sidecars are keyed by stem, so a stem that already has audio or a
    /// transcript, from a note in another folder, is taken too.
    fn create_note_in_with(
        &self,
        folder: Option<&str>,
        rand4: &mut dyn FnMut() -> u16,
    ) -> io::Result<Note> {
        let now = Utc::now();
        let dir = crate::folders::ensure_folder_dir(&self.root, folder)?;
        let taken = |path: &Path| {
            path.exists()
                || crate::recorder::audio_path(&self.root, path).exists()
                || crate::transcribe::transcript_path(&self.root, path).exists()
        };
        let mut path = dir.join(new_note_filename(now, rand4()));
        for _ in 0..64 {
            if !taken(&path) {
                break;
            }
            path = dir.join(new_note_filename(now, rand4()));
        }
        Ok(Note {
            folder: crate::folders::folder_of(&self.root, &path),
            path,
            title: "Untitled".to_string(),
            modified: SystemTime::now(),
            raw: false,
            snippet: crate::snippet::NO_ADDITIONAL_TEXT.to_string(),
            preview: String::new(),
        })
    }

    pub fn write_atomic(&self, path: &Path, content: &str) -> io::Result<()> {
        write_atomic(path, content)
    }

    pub fn read(&self, path: &Path) -> io::Result<String> {
        fs::read_to_string(path)
    }

    /// For listing and search, never for the editor: see `read_lossy`.
    pub fn read_for_display(&self, path: &Path) -> String {
        read_lossy(path)
    }

    pub fn list(&self) -> io::Result<Vec<Note>> {
        let mut listed = self.listed.lock().unwrap_or_else(|e| e.into_inner());
        let mut found = HashMap::new();
        collect_notes(&self.root, &self.root, &listed, &mut found, true)?;
        *listed = found;
        let mut notes: Vec<Note> = listed.values().map(|(_, note)| note.clone()).collect();
        // The path settles a tie, or notes would swap places between listings.
        notes.sort_by(|a, b| (b.modified, &a.path).cmp(&(a.modified, &b.path)));
        Ok(notes)
    }

    /// Moves the note and its audio/transcript sidecars to `<vault>/.trash/`.
    /// Returns where it went in the trash: restore that path, not the note's
    /// name, which an earlier trashed note may share.
    pub fn trash(&self, path: &Path) -> io::Result<PathBuf> {
        crate::trash::trash_note(&self.root, path)
    }

    pub fn is_in_vault(&self, path: &Path) -> bool {
        let root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        let candidate = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        candidate.starts_with(root)
    }
}

/// A note's text for titles, previews and search: bytes that are not UTF-8
/// become U+FFFD, so a note saved in another encoding still shows its title
/// and is found. A file that cannot be read at all gives a line
/// saying so. Not for the editor, which must not save a lossy copy back.
pub fn read_lossy(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(err) => format!("Unreadable note ({})", err.kind()),
    }
}

/// Creates `dir` (and its parents) and makes `dir` itself 0700. For the
/// hidden vault folders that hold recordings, transcripts, set-aside imports
/// and trashed notes: nobody but the owner reads those.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(dir)?;
    let mode = fs::metadata(dir)?.permissions().mode();
    if mode & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Atomic replace of `path`: temp file in the same directory, fsync, rename.
/// `create_new` (O_EXCL) never follows a pre-existing symlink at the temp
/// name, and the nanosecond suffix keeps concurrent writers apart. Every
/// note rewrite in the crate (autosave, transcript merge, cleanup merge)
/// goes through here.
///
/// A file that already exists keeps its permissions, and a symlink is
/// written through, not replaced by a regular file.
pub fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    write_atomic_mode(path, content, None)
}

/// `write_atomic` for a file only the owner may read (0600), whatever mode an
/// earlier copy had.
pub fn write_private(path: &Path, content: &str) -> io::Result<()> {
    write_atomic_mode(path, content, Some(0o600))
}

fn write_atomic_mode(path: &Path, content: &str, mode: Option<u32>) -> io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Write where a symlink points, so the link itself survives.
    let resolved;
    let path = if path.is_symlink() {
        resolved = fs::canonicalize(path)?;
        resolved.as_path()
    } else {
        path
    };
    let keep = match mode {
        Some(mode) => Some(mode),
        None => fs::metadata(path)
            .ok()
            .map(|meta| meta.permissions().mode() & 0o7777),
    };
    let tmp = tmp_path(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    if keep.is_some() {
        // Never wider than the target while the content is being written.
        options.mode(0o600);
    }
    // Opened out here: if the name is taken, the file is somebody else's and
    // the cleanup below must not delete it.
    let mut file = options.open(&tmp)?;
    let result = (|| {
        file.write_all(content.as_bytes())?;
        if let Some(mode) = keep {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Process-seeded randomness from the standard hasher; no extra dependency.
fn random_u16() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.finish() as u16
}

/// `.<name>.<pid>-<n>-<nanos>.tmp` next to `path`: the pid keeps processes
/// apart and the counter keeps this process's own writes apart, whatever
/// the clock says.
fn tmp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(
        ".{}-{}-{nanos:08x}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    match path.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Walks `dir` recursively. Only the vault root itself may fail the walk;
/// an unreadable subdirectory is reported on stderr and skipped, and
/// symlinked directories are not followed (no loops, no wandering out).
/// A file `known` already has, unchanged, is not read again.
fn collect_notes(
    root: &Path,
    dir: &Path,
    known: &HashMap<PathBuf, (Stamp, Note)>,
    out: &mut HashMap<PathBuf, (Stamp, Note)>,
    is_root: bool,
) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) if is_root => return Err(err),
        Err(err) => {
            eprintln!("notataka: skipping {}: {err}", dir.display());
            return Ok(());
        }
    };
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_notes(root, &path, known, out, false)?;
            continue;
        }
        if file_type.is_symlink() && path.is_dir() {
            continue;
        }
        if !name.to_ascii_lowercase().ends_with(".md") {
            continue;
        }
        // Taken before the read: a write in between is seen next time.
        // Follows a symlinked note to the file that holds its text.
        let meta = fs::metadata(&path).ok();
        let stamp = meta.as_ref().map(Stamp::of);
        if let Some(same) = known.get(&path).filter(|(s, _)| Some(*s) == stamp) {
            out.insert(path, same.clone());
            continue;
        }
        let content = read_lossy(&path);
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let folder = crate::folders::folder_of(root, &path);
        let note = Note {
            path: path.clone(),
            title: title_from_markdown(&content),
            modified,
            raw: crate::raw::is_raw_note(&content),
            snippet: crate::snippet::snippet_from_markdown(&content),
            preview: crate::snippet::tile_preview(&content),
            folder,
        };
        out.insert(path, (stamp.unwrap_or_default(), note));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_second_listing_reads_only_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        for name in ["a", "b"] {
            std::fs::write(dir.path().join(format!("{name}.md")), "# Old\n").unwrap();
        }
        vault.list().unwrap();
        // Mark what is remembered, to tell it from what is read.
        for (_, note) in vault.listed.lock().unwrap().values_mut() {
            note.title = "Remembered".into();
        }
        let titles = || {
            let mut t: Vec<_> = vault.list().unwrap().into_iter().collect();
            t.sort_by(|x, y| x.path.cmp(&y.path));
            t.into_iter().map(|n| n.title).collect::<Vec<_>>()
        };
        assert_eq!(titles(), ["Remembered", "Remembered"]);
        // Same length, same modified time: still a change.
        let b = dir.path().join("b.md");
        let modified = std::fs::metadata(&b).unwrap().modified().unwrap();
        std::fs::write(&b, "# New\n").unwrap();
        let file = std::fs::File::options().write(true).open(&b).unwrap();
        file.set_modified(modified).unwrap();
        assert_eq!(titles(), ["Remembered", "New"]);
        std::fs::remove_file(&b).unwrap();
        assert_eq!(titles(), ["Remembered"]);
    }

    #[test]
    fn listed_notes_carry_a_tile_preview() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# T\n\nfirst line\nsecond line\n").unwrap();
        let notes = vault.list().unwrap();
        assert_eq!(notes[0].preview, "first line second line");
    }

    #[test]
    fn filename_format() {
        let t = chrono::Utc
            .with_ymd_and_hms(2026, 9, 10, 19, 8, 31)
            .unwrap();
        assert_eq!(new_note_filename(t, 0xa3f2), "2026-09-10-190831-a3f2.md");
    }

    #[test]
    fn note_filenames_are_recognised() {
        assert!(is_note_filename("2026-09-10-190831-a3f2.md"));
        assert!(!is_note_filename("2026-09-10-190831-a3f2.txt"));
        assert!(!is_note_filename("memo.md"));
        assert!(!is_note_filename("2026-09-10-190831-zzzz.md"));
        assert!(!is_note_filename("x2026-09-10-190831-a3f2.md"));
    }

    #[test]
    fn create_write_list_read() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let note = vault.create_note().unwrap();
        assert!(note.path.starts_with(dir.path()));
        assert!(note
            .path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with(".md"));
        vault.write_atomic(&note.path, "# Hello\n\nbody\n").unwrap();
        let listed = vault.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "Hello");
        assert_eq!(vault.read(&note.path).unwrap(), "# Hello\n\nbody\n");
    }

    #[test]
    fn create_note_does_not_touch_disk() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let note = vault.create_note().unwrap();
        assert!(!note.path.exists());
        assert!(vault.list().unwrap().is_empty());
    }

    #[test]
    fn list_skips_dot_directories() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join(".audio")).unwrap();
        std::fs::write(dir.path().join(".audio/skip.md"), "# Hidden").unwrap();
        std::fs::create_dir(dir.path().join("projects")).unwrap();
        std::fs::write(dir.path().join("projects/kept.md"), "# Kept").unwrap();
        let titles: Vec<_> = vault.list().unwrap().into_iter().map(|n| n.title).collect();
        assert_eq!(titles, vec!["Kept".to_string()]);
    }

    #[test]
    fn open_creates_missing_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Notes");
        Vault::open(&root).unwrap();
        assert!(root.is_dir());
    }

    #[test]
    fn write_is_atomic_same_dir() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let path = dir.path().join("n.md");
        vault.write_atomic(&path, "ok").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ok");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path() != path)
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn list_fills_the_snippet() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# Grocery\n\nmilk, eggs\n").unwrap();
        let notes = vault.list().unwrap();
        assert_eq!(notes[0].snippet, "milk, eggs");
    }

    #[test]
    fn list_fills_folder() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        std::fs::write(dir.path().join("work/a.md"), "# A\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "# B\n").unwrap();
        let notes = vault.list().unwrap();
        let a = notes.iter().find(|n| n.title == "A").unwrap();
        let b = notes.iter().find(|n| n.title == "B").unwrap();
        assert_eq!(a.folder.as_deref(), Some("work"));
        assert_eq!(b.folder, None);
    }

    #[test]
    fn create_note_in_folder_creates_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let note = vault.create_note_in(Some("work")).unwrap();
        assert!(note.path.starts_with(dir.path().join("work")));
        assert!(dir.path().join("work").is_dir());
        assert_eq!(note.folder.as_deref(), Some("work"));
        let root = vault.create_note_in(None).unwrap();
        assert_eq!(root.path.parent().unwrap(), dir.path());
    }

    #[test]
    fn trash_moves_to_dot_trash() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let note = vault.create_note().unwrap();
        vault.write_atomic(&note.path, "x").unwrap();
        vault.trash(&note.path).unwrap();
        assert!(!note.path.exists());
        assert!(vault.list().unwrap().is_empty());
    }

    #[test]
    fn whitespace_only_is_not_content() {
        assert!(!has_content("  \n\t"));
        assert!(has_content("a"));
    }

    #[test]
    fn persist_note_when_recorded_even_if_empty() {
        assert!(should_persist_note("", true));
        assert!(should_persist_note("  \n\t", true));
        assert!(!should_persist_note("", false));
        assert!(!should_persist_note("  \n\t", false));
        assert!(should_persist_note("hello", false));
    }
    #[test]
    fn write_does_not_follow_preplaced_symlink_temp() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("victim.txt");
        std::fs::write(&target, "untouched").unwrap();
        let path = dir.path().join("n.md");
        std::os::unix::fs::symlink(&target, dir.path().join("n.md.tmp")).unwrap();
        vault.write_atomic(&path, "note body").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "note body");
        assert!(!path.is_symlink());
    }

    #[test]
    fn create_note_skips_existing_path_on_collision() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let mut draws = vec![0u16, 0, 1].into_iter();
        let mut rand = move || draws.next().unwrap();
        let first = vault.create_note_with(&mut rand).unwrap();
        vault.write_atomic(&first.path, "x").unwrap();
        let second = vault.create_note_with(&mut rand).unwrap();
        assert_ne!(first.path, second.path);
        assert!(!second.path.exists());
    }

    #[test]
    fn create_note_skips_a_stem_that_has_a_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let mut draws = vec![0u16, 0, 1].into_iter();
        let mut rand = move || draws.next().unwrap();
        let first = vault.create_note_with(&mut rand).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &first.path);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        std::fs::write(&wav, "audio of a note elsewhere").unwrap();
        let second = vault.create_note_with(&mut rand).unwrap();
        assert_ne!(first.path, second.path);
    }

    #[test]
    fn list_survives_symlink_loop() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A").unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        let notes = vault.list().unwrap();
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn list_skips_unreadable_subdir() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A").unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("b.md"), "# B").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = vault.list();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        let titles: Vec<_> = result.unwrap().into_iter().map(|n| n.title).collect();
        assert_eq!(titles, vec!["A".to_string()]);
    }
}

#[cfg(test)]
mod permission_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Autosave must not widen a file the user had tightened.
    #[test]
    fn write_atomic_keeps_the_mode_of_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        fs::write(&note, "a").unwrap();
        fs::set_permissions(&note, fs::Permissions::from_mode(0o600)).unwrap();
        write_atomic(&note, "b").unwrap();
        assert_eq!(fs::read_to_string(&note).unwrap(), "b");
        assert_eq!(mode(&note), 0o600);
        fs::set_permissions(&note, fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&note, "c").unwrap();
        assert_eq!(mode(&note), 0o640);
    }

    #[test]
    fn write_atomic_writes_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "a").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "b").unwrap();
        assert!(link.is_symlink(), "the link became a regular file");
        assert_eq!(fs::read_to_string(&real).unwrap(), "b");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    /// Temp names never repeat, so one writer cannot delete another's.
    #[test]
    fn temp_names_are_unique_within_and_across_writes() {
        let path = Path::new("/v/n.md");
        let a = tmp_path(path);
        let b = tmp_path(path);
        assert_ne!(a, b);
        assert!(a
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains(&format!(".{}-", std::process::id())));
        assert_eq!(a.parent(), path.parent());
    }

    #[test]
    fn a_note_that_is_not_utf8_still_lists_with_its_title() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        fs::write(dir.path().join("latin1.md"), b"# Caf\xe9 plans\n\nbody\n").unwrap();
        let notes = vault.list().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Caf\u{fffd} plans");
        let found = crate::search::search(&vault, "plans").unwrap();
        assert_eq!(found.len(), 1);
        assert!(read_lossy(&dir.path().join("missing.md")).starts_with("Unreadable note"));
    }

    #[test]
    fn private_files_and_dirs_are_the_owners_only() {
        let dir = tempfile::tempdir().unwrap();
        let hidden = dir.path().join("vault").join(".transcripts");
        create_private_dir(&hidden).unwrap();
        assert_eq!(mode(&hidden), 0o700);
        // An older, wider one is tightened.
        fs::set_permissions(&hidden, fs::Permissions::from_mode(0o755)).unwrap();
        create_private_dir(&hidden).unwrap();
        assert_eq!(mode(&hidden), 0o700);

        let file = hidden.join("t.md");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&file, "new").unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    }

    #[test]
    fn a_vault_notataka_creates_is_private_and_an_existing_one_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh");
        Vault::open(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700);
        let shared = dir.path().join("shared");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
        Vault::open(&shared).unwrap();
        assert_eq!(mode(&shared), 0o755);
    }
}
