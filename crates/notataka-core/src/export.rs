//! One-way copies of notes for other apps. Obsidian for now; another target
//! is another function beside `export_obsidian`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::note::Note;
use crate::vault::Vault;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// `(note, its copy)`.
    pub exported: Vec<(PathBuf, PathBuf)>,
    /// `(note, why)`.
    pub failures: Vec<(PathBuf, String)>,
}

/// Where transcripts go in the export.
const TRANSCRIPTS: &str = "Transcripts";
const UNTITLED: &str = "Untitled";
const NAME_CHARS: usize = 120;
/// File systems stop at 255 bytes; this leaves room for ` (transcript) 99.md`.
const NAME_BYTES: usize = 200;
/// Frontmatter is looked for in this much of a file.
const HEAD_BYTES: u64 = 8 * 1024;

/// Copy `notes` into `dir`, an Obsidian vault or a folder in one. A copy is
/// known by the `notataka-id` in its frontmatter: a second run updates, renames
/// and moves its own copies and never touches another file. `Err` means that
/// `dir` will not do and nothing was copied.
pub fn export_obsidian(vault: &Vault, notes: &[Note], dir: &Path) -> io::Result<ExportReport> {
    check_target(vault, dir)?;
    let shared = shared_stems(&vault.list()?);
    let mut target = Target::scan(vault, dir)?;
    let mut report = ExportReport::default();
    for note in notes {
        match export_note(vault, note, &shared, &mut target) {
            Ok((copy, problem)) => {
                report.exported.push((note.path.clone(), copy));
                report
                    .failures
                    .extend(problem.map(|why| (note.path.clone(), why)));
            }
            Err(err) => report.failures.push((note.path.clone(), err.to_string())),
        }
    }
    Ok(report)
}

/// One line on how it went.
pub fn export_message(report: &ExportReport, dir: &Path) -> String {
    let mut parts = Vec::new();
    match report.exported.len() {
        0 if report.failures.is_empty() => return "Nothing to export".to_string(),
        0 => parts.push("Nothing was exported".to_string()),
        1 => parts.push(format!("Exported 1 note to {}", dir.display())),
        n => parts.push(format!("Exported {n} notes to {}", dir.display())),
    }
    if let Some((_, why)) = report.failures.first() {
        parts.push(match report.failures.len() {
            1 => format!("1 problem: {why}"),
            n => format!("{n} problems, the first: {why}"),
        });
    }
    parts.join(" \u{b7} ")
}

/// The folder must be there and writable, and must not be Notataka's own: copies
/// in the vault would be notes.
fn check_target(vault: &Vault, dir: &Path) -> io::Result<()> {
    if !fs::metadata(dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{} is not a folder", dir.display()),
        ));
    }
    if vault.is_in_vault(dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is in the Notataka vault", dir.display()),
        ));
    }
    let probe = dir.join(format!(".notataka-export-{}", std::process::id()));
    fs::File::options()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    fs::remove_file(&probe)
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// File names that more than one note has.
fn shared_stems(all: &[Note]) -> HashSet<String> {
    let mut seen = HashSet::new();
    all.iter()
        .map(|n| stem_of(&n.path))
        .filter(|stem| !seen.insert(stem.clone()))
        .collect()
}

/// What an earlier export left in the folder, and which names are taken.
struct Target {
    dir: PathBuf,
    /// `notataka-id` to the files that carry it, in path order.
    ours: HashMap<String, Vec<PathBuf>>,
    /// Lower case: some systems Obsidian syncs to ignore case.
    taken: HashSet<String>,
}

fn folded(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

impl Target {
    fn scan(vault: &Vault, dir: &Path) -> io::Result<Self> {
        let mut target = Self {
            dir: dir.to_path_buf(),
            ours: HashMap::new(),
            taken: HashSet::new(),
        };
        target.scan_dir(vault, dir)?;
        for files in target.ours.values_mut() {
            files.sort();
        }
        Ok(target)
    }

    fn scan_dir(&mut self, vault: &Vault, dir: &Path) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            self.taken.insert(folded(&path));
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if !vault.is_in_vault(&path) {
                    self.scan_dir(vault, &path)?;
                }
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "md") {
                if let Some(id) = read_id(&path) {
                    self.ours.entry(id).or_default().push(path);
                }
            }
        }
        Ok(())
    }

    /// Write the copy known as `id` to `folder` under `name`, or `name 2` and
    /// so on when that is somebody else's. An earlier copy is brought along.
    fn put(&mut self, id: &str, folder: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
        let in_place =
            |path: &PathBuf| path.parent() == Some(folder) && is_numbered(&stem_of(path), name);
        let earlier = self.ours.get(id).and_then(|files| {
            let right = files.iter().find(|p| in_place(p));
            right.or_else(|| files.first()).cloned()
        });
        let path = match &earlier {
            Some(path) if in_place(path) => path.clone(),
            _ => {
                let path = self.free(folder, name);
                fs::create_dir_all(folder)?;
                if let Some(old) = &earlier {
                    fs::rename(old, &path)?;
                    self.taken.remove(&folded(old));
                }
                path
            }
        };
        self.taken.insert(folded(&path));
        self.ours.insert(id.to_string(), vec![path.clone()]);
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            crate::vault::write_atomic(&path, text)?;
        }
        Ok(path)
    }

    fn free(&self, folder: &Path, name: &str) -> PathBuf {
        (1..)
            .map(|n| match n {
                1 => folder.join(format!("{name}.md")),
                n => folder.join(format!("{name} {n}.md")),
            })
            .find(|p| !self.taken.contains(&folded(p)) && !p.exists())
            .expect("some number is free")
    }
}

/// `Plan`, or `Plan 2`.
fn is_numbered(stem: &str, name: &str) -> bool {
    match stem.strip_prefix(name) {
        Some("") => true,
        Some(rest) => rest
            .strip_prefix(' ')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        None => false,
    }
}

/// The copy, and what was wrong with it if anything.
fn export_note(
    vault: &Vault,
    note: &Note,
    shared: &HashSet<String>,
    target: &mut Target,
) -> io::Result<(PathBuf, Option<String>)> {
    let bytes = fs::read(&note.path)?;
    let mut body = String::from_utf8_lossy(&bytes).into_owned();
    let stem = stem_of(&note.path);
    // The stem survives a move in Notataka; the path only names a note whose
    // stem is not its own.
    let id = match crate::paths::vault_relative(vault.root(), &note.path) {
        Some(rel) if shared.contains(&stem) => rel.with_extension("").display().to_string(),
        _ => stem.clone(),
    };
    let name = file_name(&crate::title::title_from_markdown(&body));
    let folder = match crate::folders::folder_of(vault.root(), &note.path) {
        Some(folder) => target.dir.join(folder),
        None => target.dir.clone(),
    };
    if vault.is_in_vault(&folder) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is in the Notataka vault", folder.display()),
        ));
    }
    let created = created_from_stem(&stem);
    let mut problem = None;
    if let Some(link) = crate::process::find_transcript_link(&body) {
        let words =
            crate::transcribe::transcript_dir(vault.root()).join(format!("{}.txt", link.stem));
        match fs::read(&words) {
            Ok(words) => {
                let words = String::from_utf8_lossy(&words);
                let text = match link.header.as_str() {
                    "" => format!("{}\n", words.trim_end()),
                    header => format!("{header}\n\n{}\n", words.trim_end()),
                };
                let copy = target.put(
                    &format!("{id}.transcript"),
                    &target.dir.join(TRANSCRIPTS),
                    &format!("{name} (transcript)"),
                    &with_id(&text, &format!("{id}.transcript"), created.as_deref()),
                )?;
                body.replace_range(link.start..link.end, &format!("[[{}]]\n", stem_of(&copy)));
            }
            Err(err) => problem = Some(format!("no transcript for \u{201c}{name}\u{201d}: {err}")),
        }
    }
    let copy = target.put(
        &id,
        &folder,
        &name,
        &with_id(&body, &id, created.as_deref()),
    )?;
    Ok((copy, problem))
}

/// A title as a file name Obsidian can link to.
fn file_name(title: &str) -> String {
    let kept: String = title
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !"\\/:*?\"<>|#^[]".contains(*c))
        .collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut name = String::new();
    // A leading dot hides the file from Obsidian.
    for c in joined
        .trim_start_matches(['.', ' '])
        .chars()
        .take(NAME_CHARS)
    {
        if name.len() + c.len_utf8() > NAME_BYTES {
            break;
        }
        name.push(c);
    }
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        UNTITLED.to_string()
    } else {
        name.to_string()
    }
}

/// When the note was made, from its file name (UTC), as local time without an
/// offset: the form Obsidian shows as a date.
fn created_from_stem(stem: &str) -> Option<String> {
    use chrono::{Local, NaiveDateTime};
    if !crate::vault::is_note_filename(&format!("{stem}.md")) {
        return None;
    }
    let made = NaiveDateTime::parse_from_str(stem.get(..17)?, "%Y-%m-%d-%H%M%S").ok()?;
    let local = made.and_utc().with_timezone(&Local);
    Some(local.format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// The frontmatter of `text`, fences included; empty when it has none.
fn frontmatter(text: &str) -> &str {
    &text[..text.len() - crate::title::skip_frontmatter(text).len()]
}

/// `text` with `notataka-id` and `created` in its frontmatter. What the user has
/// there stays, a `created` of their own too.
fn with_id(text: &str, id: &str, created: Option<&str>) -> String {
    let front = frontmatter(text);
    let body = &text[front.len()..];
    let mut out = String::from("---\n");
    let mut dated = false;
    let inner = front.lines().skip(1);
    for line in inner.take(front.lines().count().saturating_sub(2)) {
        if line.starts_with("notataka-id:") {
            continue;
        }
        dated |= line.starts_with("created:");
        out.push_str(line);
        out.push('\n');
    }
    // Quoted as JSON, which YAML reads the same way: a stem can be anything.
    out.push_str(&format!("notataka-id: {}\n", serde_json::json!(id)));
    if let (Some(created), false) = (created, dated) {
        out.push_str(&format!("created: {created}\n"));
    }
    out.push_str("---\n");
    if front.is_empty() {
        out.push('\n');
    }
    out.push_str(body);
    out
}

fn read_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head);
    let value = frontmatter(&head)
        .lines()
        .find_map(|line| line.strip_prefix("notataka-id:"))?
        .trim();
    // Obsidian drops quotes it does not need when it edits the frontmatter.
    let id = serde_json::from_str(value).unwrap_or_else(|_| value.trim_matches('\'').to_string());
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fix {
        dir: tempfile::TempDir,
        vault: Vault,
    }

    impl Fix {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("out")).unwrap();
            let vault = Vault::open(dir.path().join("vault")).unwrap();
            Self { dir, vault }
        }

        fn out(&self) -> PathBuf {
            self.dir.path().join("out")
        }

        fn note(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.vault.root().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn export(&self) -> ExportReport {
            let mut notes = self.vault.list().unwrap();
            notes.sort_by(|a, b| a.path.cmp(&b.path));
            export_obsidian(&self.vault, &notes, &self.out()).unwrap()
        }

        /// Every file in the export, relative and sorted.
        fn files(&self) -> Vec<String> {
            fn walk(dir: &Path, root: &Path, all: &mut Vec<String>) {
                for entry in fs::read_dir(dir).unwrap().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        walk(&path, root, all);
                    } else {
                        all.push(path.strip_prefix(root).unwrap().display().to_string());
                    }
                }
            }
            let mut all = Vec::new();
            walk(&self.out(), &self.out(), &mut all);
            all.sort();
            all
        }

        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.out().join(rel)).unwrap()
        }
    }

    const A: &str = "2026-09-10-120000-aaaa.md";
    const B: &str = "2026-09-11-120000-bbbb.md";

    #[test]
    fn file_names_come_from_titles() {
        assert_eq!(file_name("Garden plan"), "Garden plan");
        assert_eq!(file_name("a/b\\c: d*? \"e\" <f>|#^[g]"), "abc d e fg");
        assert_eq!(file_name("  two \t spaces "), "two spaces");
        assert_eq!(file_name("???"), "Untitled");
        assert_eq!(file_name(".hidden"), "hidden");
        assert_eq!(file_name("etc."), "etc");
        assert_eq!(file_name(&"x".repeat(300)).chars().count(), 120);
        let wide = file_name(&"\u{1f331}".repeat(120));
        assert!(wide.len() <= 200 && wide.chars().all(|c| c == '\u{1f331}'));
    }

    #[test]
    fn notes_keep_their_folder_and_get_an_id() {
        let f = Fix::new();
        let a = f.note(A, "# Garden plan\n\nbeans\n");
        let b = f.note(&format!("projects/{B}"), "# Notataka\n");
        let report = f.export();
        assert!(report.failures.is_empty());
        assert_eq!(f.files(), ["Garden plan.md", "projects/Notataka.md"]);
        assert!(report
            .exported
            .contains(&(a, f.out().join("Garden plan.md"))));
        assert!(report
            .exported
            .contains(&(b, f.out().join("projects/Notataka.md"))));
        let text = f.read("Garden plan.md");
        let created = created_from_stem("2026-09-10-120000-aaaa").unwrap();
        assert_eq!(
            text,
            format!("---\nnotataka-id: \"2026-09-10-120000-aaaa\"\ncreated: {created}\n---\n\n# Garden plan\n\nbeans\n")
        );
        assert_eq!(created.len(), "2026-09-10T12:00:00".len());
    }

    #[test]
    fn frontmatter_the_note_has_is_kept() {
        let f = Fix::new();
        f.note(
            A,
            "---\ntags: [x]\ncreated: 2020-01-01\nnotataka-id: old\n---\n# T\n\nb\n",
        );
        f.export();
        assert_eq!(
            f.read("T.md"),
            "---\ntags: [x]\ncreated: 2020-01-01\nnotataka-id: \"2026-09-10-120000-aaaa\"\n---\n# T\n\nb\n"
        );
    }

    #[test]
    fn titles_that_clash_are_numbered_without_regard_to_case() {
        let f = Fix::new();
        f.note(A, "# Plan\n");
        f.note(B, "# plan\n");
        f.note("todo.md", "# Plan\n");
        f.export();
        assert_eq!(f.files(), ["Plan 3.md", "Plan.md", "plan 2.md"]);
        // And stay what they are.
        let report = f.export();
        assert_eq!(f.files(), ["Plan 3.md", "Plan.md", "plan 2.md"]);
        assert_eq!(report.exported.len(), 3);
    }

    #[test]
    fn a_linked_transcript_is_copied_and_linked_as_a_wikilink() {
        let f = Fix::new();
        let stem = "2026-09-10-120000-aaaa";
        f.note(
            &format!("Work/{A}"),
            &format!("# Garden\n\n## Summary\n\nbeans\n\n[Transcript \u{b7} 2026-09-10 14:00 \u{b7} 0:30](../.transcripts/{stem}.txt)\n"),
        );
        let words = crate::transcribe::transcript_dir(f.vault.root()).join(format!("{stem}.txt"));
        fs::create_dir_all(words.parent().unwrap()).unwrap();
        fs::write(&words, "so the beans").unwrap();
        f.export();
        assert_eq!(
            f.files(),
            ["Transcripts/Garden (transcript).md", "Work/Garden.md"]
        );
        assert!(f
            .read("Work/Garden.md")
            .ends_with("beans\n\n[[Garden (transcript)]]\n"));
        let transcript = f.read("Transcripts/Garden (transcript).md");
        assert!(transcript.contains(&format!("notataka-id: \"{stem}.transcript\"")));
        assert!(transcript.ends_with("---\n\n2026-09-10 14:00 \u{b7} 0:30\n\nso the beans\n"));

        // A new title takes both files along.
        f.note(
            &format!("Work/{A}"),
            &format!("# Peas\n\n[Transcript](../.transcripts/{stem}.txt)\n"),
        );
        f.export();
        assert_eq!(
            f.files(),
            ["Transcripts/Peas (transcript).md", "Work/Peas.md"]
        );
    }

    #[test]
    fn a_missing_transcript_is_reported_and_the_note_still_goes() {
        let f = Fix::new();
        f.note(A, "# T\n\n[Transcript](.transcripts/gone.txt)\n");
        let report = f.export();
        assert_eq!(report.exported.len(), 1);
        assert_eq!(report.failures.len(), 1);
        assert!(f
            .read("T.md")
            .contains("[Transcript](.transcripts/gone.txt)"));
    }

    #[test]
    fn a_raw_note_keeps_its_transcript_inside() {
        let f = Fix::new();
        let body = "# T\n\n## Transcript\n\n2026-09-10 14:00\n\nwords\n";
        f.note(A, body);
        f.export();
        assert_eq!(f.files(), ["T.md"]);
        assert!(f.read("T.md").ends_with(body));
    }

    #[test]
    fn a_second_run_updates_renames_and_moves_only_its_own_files() {
        let f = Fix::new();
        let a = f.note(A, "# Plan\n\none\n");
        fs::write(f.out().join("Plan.md"), "mine").unwrap();
        f.export();
        assert_eq!(f.files(), ["Plan 2.md", "Plan.md"]);
        assert_eq!(f.read("Plan.md"), "mine");

        f.note(A, "# Plan\n\ntwo\n");
        f.export();
        assert_eq!(f.files(), ["Plan 2.md", "Plan.md"]);
        assert!(f.read("Plan 2.md").contains("two"));

        fs::remove_file(a).unwrap();
        f.note(&format!("Work/{A}"), "# New name\n\ntwo\n");
        f.export();
        assert_eq!(f.files(), ["Plan.md", "Work/New name.md"]);
    }

    #[test]
    fn a_copy_made_in_obsidian_is_left_alone() {
        let f = Fix::new();
        f.note(A, "# Plan\n\none\n");
        f.export();
        fs::copy(f.out().join("Plan.md"), f.out().join("Another.md")).unwrap();
        f.note(A, "# Plan\n\ntwo\n");
        f.export();
        assert_eq!(f.files(), ["Another.md", "Plan.md"]);
        assert!(f.read("Another.md").contains("one"));
        assert!(f.read("Plan.md").contains("two"));
    }

    #[test]
    fn an_unchanged_file_is_not_written_again() {
        let f = Fix::new();
        f.note(A, "# Plan\n");
        f.export();
        let file = f.out().join("Plan.md");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let before = fs::metadata(&file).unwrap().modified().unwrap();
        f.export();
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn notes_that_share_a_file_name_do_not_overwrite_each_other() {
        let f = Fix::new();
        f.note("Home/todo.md", "# Todo\n\nhome\n");
        f.note("Work/todo.md", "# Todo\n\nwork\n");
        for _ in 0..2 {
            f.export();
            assert_eq!(f.files(), ["Home/Todo.md", "Work/Todo.md"]);
        }
        assert!(f
            .read("Home/Todo.md")
            .contains("notataka-id: \"Home/todo\"\n"));
        assert!(f.read("Work/Todo.md").contains("work"));
        // One note alone is still known by the same id.
        let one: Vec<Note> = f.vault.list().unwrap().into_iter().take(1).collect();
        export_obsidian(&f.vault, &one, &f.out()).unwrap();
        assert_eq!(f.files(), ["Home/Todo.md", "Work/Todo.md"]);
    }

    #[test]
    fn a_folder_that_will_not_do_stops_before_anything_is_copied() {
        let f = Fix::new();
        f.note(A, "# Plan\n");
        let notes = f.vault.list().unwrap();
        let gone = f.dir.path().join("gone");
        assert!(export_obsidian(&f.vault, &notes, &gone).is_err());
        assert!(!gone.exists());
        let inside = f.vault.root().join("Work");
        fs::create_dir_all(&inside).unwrap();
        for dir in [f.vault.root(), &inside] {
            let err = export_obsidian(&f.vault, &notes, dir).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
        assert_eq!(f.vault.list().unwrap().len(), 1);
    }

    #[test]
    fn one_note_that_fails_does_not_stop_the_rest() {
        let f = Fix::new();
        let a = f.note(A, "# A\n");
        f.note(B, "# B\n");
        let notes = f.vault.list().unwrap();
        fs::remove_file(&a).unwrap();
        let report = export_obsidian(&f.vault, &notes, &f.out()).unwrap();
        assert_eq!(f.files(), ["B.md"]);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].0, a);
    }

    #[test]
    fn the_summary_says_what_went_wrong() {
        let dir = Path::new("/home/me/Obsidian");
        let mut report = ExportReport::default();
        assert_eq!(export_message(&report, dir), "Nothing to export");
        report.exported.push(("a".into(), "b".into()));
        assert_eq!(
            export_message(&report, dir),
            "Exported 1 note to /home/me/Obsidian"
        );
        report.exported.push(("a".into(), "b".into()));
        report.failures.push(("c".into(), "no".into()));
        assert_eq!(
            export_message(&report, dir),
            "Exported 2 notes to /home/me/Obsidian \u{b7} 1 problem: no"
        );
    }
}
