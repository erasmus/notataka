//! Note shapes: processing moves the transcript out of the
//! note into `.transcripts/<stem>.txt` and leaves a link as the last line.

use std::io::{self, Write};
use std::path::Path;

use crate::cleanup::CleanupError;

const LINK_TEXT: &str = "Transcript";
const LINK_SEP: &str = " \u{b7} ";
const PROVENANCE_PREFIX: &str = "<!-- cleanup:";

/// A note the agent has written in: it can be cleaned up again.
pub fn is_processed_note(body: &str) -> bool {
    body.lines()
        .any(|line| line.trim_start().starts_with(PROVENANCE_PREFIX))
}
/// Starts the note's own copy appended to a transcript file that differed.
const NOTE_COPY_MARK: &str = "--- as it stood in the note, ";
/// Headings of the agent output in old-shape notes, which keep the transcript inline.
const OLD_HEADINGS: [&str; 3] = ["## Summary", "## Ideas", "## Actions"];

/// The agent's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReply {
    /// A leading `# ` line, taken out of the body.
    pub title: Option<String>,
    pub body: String,
}

/// Any non-empty reply. One fence wrapped around the whole reply is removed;
/// nothing else is parsed.
pub fn parse_reply(raw: &str) -> Result<AgentReply, CleanupError> {
    let text = strip_wrapping_fence(raw.trim());
    if text.is_empty() {
        return Err(CleanupError::Garbage("empty reply".into()));
    }
    let (title, body) = take_title(text);
    Ok(AgentReply {
        title,
        body: body.trim().to_string(),
    })
}

/// ```` ```markdown ```` / ```` ```md ```` around everything, or a bare
/// ```` ``` ```` around everything with no other fence inside.
fn strip_wrapping_fence(text: &str) -> &str {
    let Some(first_end) = text.find('\n') else {
        return text;
    };
    let Some(tag) = text[..first_end].trim_end().strip_prefix("```") else {
        return text;
    };
    let Some(inner) = text[first_end + 1..].strip_suffix("```") else {
        return text;
    };
    let inner_fence = inner.lines().any(|l| l.trim_start().starts_with("```"));
    match tag.trim() {
        "markdown" | "md" => inner.trim(),
        "" if !inner_fence => inner.trim(),
        _ => text,
    }
}

fn take_title(text: &str) -> (Option<String>, &str) {
    let first_end = text.find('\n').unwrap_or(text.len());
    match text[..first_end]
        .trim_end()
        .strip_prefix("# ")
        .map(str::trim)
    {
        Some(t) if !t.is_empty() => (Some(t.to_string()), &text[first_end..]),
        _ => (None, text),
    }
}

/// The link line of a processed note (its last line, unless the user typed below it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptLink {
    /// Byte offset of the line in the body.
    pub start: usize,
    /// Byte offset just past the line and its newline.
    pub end: usize,
    /// The raw note's header line; empty when it had none.
    pub header: String,
    pub target: String,
    pub stem: String,
}

pub fn link_line(header: &str, target: &str) -> String {
    if header.is_empty() {
        format!("[{LINK_TEXT}]({target})")
    } else {
        format!("[{LINK_TEXT}{LINK_SEP}{header}]({target})")
    }
}

/// `.transcripts/<stem>.txt` relative to the note's folder.
pub fn link_target(vault_root: &Path, note_path: &Path, stem: &str) -> String {
    format!(
        "{}.transcripts/{}.txt",
        "../".repeat(folder_depth(vault_root, note_path)),
        encode(stem)
    )
}

fn folder_depth(vault_root: &Path, note_path: &Path) -> usize {
    crate::paths::vault_relative(vault_root, note_path)
        .map_or(0, |rel| rel.components().count().saturating_sub(1))
}

fn encode(stem: &str) -> String {
    let mut out = String::with_capacity(stem.len());
    for c in stem.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            _ => out.push(c),
        }
    }
    out
}

fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 1..i + 3);
        let ch = match code {
            Some("25") => Some('%'),
            Some("20") => Some(' '),
            Some("28") => Some('('),
            Some("29") => Some(')'),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 3..];
            }
            None => {
                out.push('%');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The stem when `url` points at `.transcripts/<stem>.txt`, whatever the
/// `../` prefix. `None` for anything else, including URLs with a scheme.
pub fn transcript_stem_from_url(url: &str) -> Option<String> {
    if url.contains("://") {
        return None;
    }
    let (dir, file) = url.rsplit_once('/')?;
    if dir.rsplit('/').next()? != ".transcripts" {
        return None;
    }
    let stem = decode(file.strip_suffix(".txt")?);
    (!stem.is_empty()).then_some(stem)
}

/// The transcript link: the last line in the note that is one. Text the
/// user typed below it does not hide it.
pub fn find_transcript_link(body: &str) -> Option<TranscriptLink> {
    let mut found = None;
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let end = at + line.len();
        if let Some((header, target, stem)) = parse_link_line(line.trim()) {
            found = Some(TranscriptLink {
                start: at,
                end,
                header,
                target,
                stem,
            });
        }
        at = end;
    }
    found
}

/// For previews: is this line a transcript link?
pub fn is_transcript_link_line(line: &str) -> bool {
    parse_link_line(line.trim()).is_some()
}

fn parse_link_line(line: &str) -> Option<(String, String, String)> {
    let rest = line.strip_prefix('[')?.strip_suffix(')')?;
    let (label, target) = rest.split_once("](")?;
    let header = if label == LINK_TEXT {
        String::new()
    } else {
        label
            .strip_prefix(LINK_TEXT)?
            .strip_prefix(LINK_SEP)?
            .to_string()
    };
    let stem = transcript_stem_from_url(target)?;
    Some((header, target.to_string(), stem))
}

/// After a move: point the link at `.transcripts/` from the note's new folder.
pub fn relink_transcript(body: &str, vault_root: &Path, note_path: &Path) -> String {
    let Some(link) = find_transcript_link(body) else {
        return body.to_string();
    };
    let target = link_target(vault_root, note_path, &link.stem);
    if target == link.target {
        return body.to_string();
    }
    format!(
        "{}{}\n{}",
        &body[..link.start],
        link_line(&link.header, &target),
        &body[link.end..]
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Raw, or processed in the old shape: the words are under `## Transcript`.
    InNote,
    /// Processed: the words are in the linked file.
    Linked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub shape: Shape,
    /// `2026-09-25 14:30 · 6:30` or `<date> · from <file>`; empty when absent.
    pub header: String,
    /// The words, without the header line.
    pub spoken: String,
    /// Stem of the transcript file.
    pub stem: String,
}

impl Source {
    /// What the agent receives: the header, a blank line, the words.
    pub fn for_model(&self) -> String {
        if self.header.is_empty() {
            self.spoken.clone()
        } else {
            format!("{}\n\n{}", self.header, self.spoken)
        }
    }
}

/// Where this note's words are.
pub fn processing_source(
    vault_root: &Path,
    note_path: &Path,
    body: &str,
) -> Result<Source, CleanupError> {
    if let Some(link) = find_transcript_link(body) {
        let path = crate::transcribe::transcript_dir(vault_root).join(format!("{}.txt", link.stem));
        let file = std::fs::read_to_string(&path).map_err(|err| {
            CleanupError::Io(format!("cannot read .transcripts/{}.txt: {err}", link.stem))
        })?;
        let spoken = latest_copy(&file).trim().to_string();
        if spoken.is_empty() {
            return Err(CleanupError::NoTranscript);
        }
        return Ok(Source {
            shape: Shape::Linked,
            header: link.header,
            spoken,
            stem: link.stem,
        });
    }
    let (_, section) = split_at_transcript(body).ok_or(CleanupError::NoTranscript)?;
    let text = skip_line(section).trim();
    let (header, spoken) = split_header(text);
    if spoken.is_empty()
        || spoken == crate::raw::TRANSCRIBING_MARKER
        || crate::raw::has_failed_transcript(&spoken)
    {
        return Err(CleanupError::NoTranscript);
    }
    let stem = crate::recorder::note_stem(note_path)
        .unwrap_or("note")
        .to_string();
    Ok(Source {
        shape: Shape::InNote,
        header,
        spoken,
        stem,
    })
}

pub(crate) fn split_at_transcript(body: &str) -> Option<(&str, &str)> {
    let (start, _) = crate::transcribe::transcript_heading(body)?;
    Some((&body[..start], &body[start..]))
}

fn skip_line(section: &str) -> &str {
    section.find('\n').map_or("", |i| &section[i + 1..])
}

fn split_header(text: &str) -> (String, String) {
    let first_end = text.find('\n').unwrap_or(text.len());
    let first = text[..first_end].trim();
    if crate::transcribe::is_take_header(first) {
        (first.to_string(), text[first_end..].trim().to_string())
    } else {
        (String::new(), text.to_string())
    }
}

fn latest_copy(file: &str) -> &str {
    let mut at = 0;
    let mut start = 0;
    for line in file.split_inclusive('\n') {
        at += line.len();
        if line.starts_with(NOTE_COPY_MARK) {
            start = at;
        }
    }
    &file[start..]
}

/// Make sure `.transcripts/<stem>.txt` holds `spoken` before the note lets
/// go of it. Missing: written. Same words: left alone.
/// Different words (earlier takes, corrections): the note's copy is appended
/// under a marker line. The file is never truncated.
pub fn ensure_transcript_file(
    vault_root: &Path,
    note_path: &Path,
    spoken: &str,
    now: chrono::DateTime<chrono::Local>,
) -> io::Result<()> {
    let path = crate::transcribe::transcript_path(vault_root, note_path);
    match std::fs::read_to_string(&path) {
        Ok(existing) => {
            if latest_copy(&existing).trim() == spoken.trim() {
                return Ok(());
            }
            let mut file = std::fs::OpenOptions::new().append(true).open(&path)?;
            write!(
                file,
                "\n\n{NOTE_COPY_MARK}{} ---\n\n{}\n",
                now.format("%Y-%m-%d %H:%M"),
                spoken.trim()
            )?;
            file.sync_all()
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(crate::transcribe::transcript_dir(vault_root))?;
            crate::vault::write_atomic(&path, spoken.trim())
        }
        Err(err) => Err(err),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Processed {
    pub text: String,
    /// The note was already in the new shape: the caller offers Undo.
    pub reprocessed: bool,
}

/// The note in the new shape. Pure: does not touch files.
pub fn apply_reply(
    body: &str,
    vault_root: &Path,
    note_path: &Path,
    source: &Source,
    reply: &AgentReply,
    provenance: &str,
) -> Result<Processed, CleanupError> {
    let mut below = "";
    let (kept, reprocessed) = match source.shape {
        Shape::InNote => {
            let (preamble, _) = split_at_transcript(body).ok_or(CleanupError::NoTranscript)?;
            // Only a note processed before linked transcripts holds earlier
            // agent output; headings typed in a raw note are the user's.
            if crate::raw::is_raw_note(body) {
                (preamble.to_string(), false)
            } else {
                (strip_old_output(preamble), false)
            }
        }
        Shape::Linked => {
            let link = find_transcript_link(body).ok_or(CleanupError::NoTranscript)?;
            below = body[link.end..].trim();
            (
                cut_at_last_provenance(&body[..link.start]).to_string(),
                true,
            )
        }
    };
    let kept = with_title(&kept, reply.title.as_deref());
    let mut out = String::new();
    let kept = kept.trim_end();
    if !kept.is_empty() {
        out.push_str(kept);
        out.push_str("\n\n");
    }
    let provenance = provenance.trim();
    if !provenance.is_empty() {
        out.push_str(provenance);
        out.push('\n');
    }
    let answer = reply.body.trim();
    if !answer.is_empty() {
        out.push_str(answer);
        out.push_str("\n\n");
    } else if !provenance.is_empty() {
        out.push('\n');
    }
    let target = link_target(vault_root, note_path, &source.stem);
    out.push_str(&link_line(&source.header, &target));
    out.push('\n');
    if !below.is_empty() {
        out.push('\n');
        out.push_str(below);
        out.push('\n');
    }
    Ok(Processed {
        text: out,
        reprocessed,
    })
}

/// Read the source, make sure the transcript file holds it, build the note.
/// The caller writes the result; until it does, the note keeps its transcript.
pub fn process_body(
    vault_root: &Path,
    note_path: &Path,
    body: &str,
    reply: &AgentReply,
    provenance: &str,
) -> Result<Processed, CleanupError> {
    let source = processing_source(vault_root, note_path, body)?;
    if source.shape == Shape::InNote {
        ensure_transcript_file(vault_root, note_path, &source.spoken, chrono::Local::now())
            .map_err(|err| CleanupError::Io(format!("cannot save the transcript file: {err}")))?;
    }
    apply_reply(body, vault_root, note_path, &source, reply, provenance)
}

/// Text above the last provenance line; all of it when there is none, so
/// nothing the user wrote is dropped.
fn cut_at_last_provenance(above: &str) -> &str {
    let mut at = 0;
    let mut cut = above.len();
    for line in above.split_inclusive('\n') {
        if line.trim_start().starts_with(PROVENANCE_PREFIX) {
            cut = at;
        }
        at += line.len();
    }
    &above[..cut]
}

/// The preamble of an in-note transcript without earlier agent output:
/// provenance lines and the old Summary / Ideas / Actions blocks.
fn strip_old_output(preamble: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in preamble.lines() {
        let trimmed = line.trim_end();
        if line.trim_start().starts_with(PROVENANCE_PREFIX) {
            continue;
        }
        if OLD_HEADINGS.contains(&trimmed) {
            skipping = true;
            continue;
        }
        if skipping && trimmed.starts_with("## ") && !trimmed.starts_with("###") {
            skipping = false;
        }
        if skipping {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// A placeholder H1 takes the agent's title; any other H1 stays. With no
/// H1 and nothing typed, the agent's title becomes the H1.
fn with_title(kept: &str, title: Option<&str>) -> String {
    let rest = kept.trim_start();
    let first_end = rest.find('\n').unwrap_or(rest.len());
    let h1 = rest[..first_end].trim_end().strip_prefix("# ");
    match (h1, title) {
        (Some(h1), Some(t)) if crate::raw::is_ramble_placeholder(h1.trim()) => {
            format!("# {t}{}", &rest[first_end..])
        }
        (None, Some(t)) if rest.trim().is_empty() => format!("# {t}"),
        _ => rest.to_string(),
    }
}

/// Headless (`notataka cleanup`, auto-cleanup from the CLI): process the note file.
pub fn process_note_file(
    ai: &crate::config::AiConfig,
    instruction: &str,
    vault_root: &Path,
    note_path: &Path,
) -> Result<(), CleanupError> {
    process_note_file_with(vault_root, note_path, &ai.describe(), |input| {
        crate::provider::complete(ai, instruction, input)
    })
}

pub fn process_note_file_with<F>(
    vault_root: &Path,
    note_path: &Path,
    describe: &str,
    complete: F,
) -> Result<(), CleanupError>
where
    F: FnOnce(&str) -> Result<String, CleanupError>,
{
    let body =
        std::fs::read_to_string(note_path).map_err(|err| CleanupError::Io(err.to_string()))?;
    let source = processing_source(vault_root, note_path, &body)?;
    let reply = parse_reply(&complete(&source.for_model())?)?;
    let provenance = crate::provider::provenance_line(describe, chrono::Local::now());
    // The model call takes up to minutes. Build the result from the note as
    // it is now, so text typed and saved meanwhile is kept.
    let body =
        std::fs::read_to_string(note_path).map_err(|err| CleanupError::Io(err.to_string()))?;
    let processed = process_body(vault_root, note_path, &body, &reply, &provenance)?;
    crate::vault::write_atomic(note_path, &processed.text)
        .map_err(|err| CleanupError::Io(err.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const RAW: &str = "# Ramble 2026-09-25 14:30\n\n## Transcript\n\n2026-09-25 14:30 \u{b7} 6:30\n\nbuy milk and call the dentist\n";
    #[test]
    fn a_processed_note_is_told_from_a_raw_one() {
        assert!(is_processed_note(&format!("# T\n\n{PROV}\n## Summary\n")));
        assert!(!is_processed_note("# T\n\n## Transcript\n\nh\n\nwords\n"));
        assert!(!is_processed_note("typed `<!-- cleanup:` myself"));
    }

    const PROV: &str = "<!-- cleanup: cli:claude 2026-09-30 14:41 -->";

    fn reply(title: Option<&str>, body: &str) -> AgentReply {
        AgentReply {
            title: title.map(str::to_string),
            body: body.to_string(),
        }
    }

    /// What was saved while the model ran is in the result.
    #[test]
    fn headless_cleanup_keeps_text_saved_during_the_model_call() {
        let (dir, note) = vault();
        std::fs::write(&note, RAW).unwrap();
        let during = note.clone();
        process_note_file_with(dir.path(), &note, "test", move |_input| {
            let typed = RAW.replace(
                "# Ramble 2026-09-25 14:30\n\n",
                "# Ramble 2026-09-25 14:30\n\ntyped while waiting\n\n",
            );
            std::fs::write(&during, typed).unwrap();
            Ok("## Summary\n\nMilk and dentist.\n".to_string())
        })
        .unwrap();
        let out = std::fs::read_to_string(&note).unwrap();
        assert!(out.contains("typed while waiting"), "{out}");
        assert!(out.contains("Milk and dentist."), "{out}");
    }

    fn vault() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-09-25-123000-a3f2.md");
        (dir, note)
    }

    // --- parse_reply ---

    #[test]
    fn reply_title_is_taken_out_of_the_body() {
        let r = parse_reply("# Errands\n\n## Summary\nmilk\n").unwrap();
        assert_eq!(r, reply(Some("Errands"), "## Summary\nmilk"));
    }

    #[test]
    fn reply_without_title_is_kept_whole() {
        let r = parse_reply("Just a paragraph.\n\n- one\n").unwrap();
        assert_eq!(r, reply(None, "Just a paragraph.\n\n- one"));
    }

    #[test]
    fn empty_reply_is_rejected() {
        assert!(matches!(
            parse_reply("  \n "),
            Err(CleanupError::Garbage(_))
        ));
        assert!(matches!(
            parse_reply("```markdown\n\n```"),
            Err(CleanupError::Garbage(_))
        ));
    }

    #[test]
    fn markdown_fence_around_the_whole_reply_is_removed() {
        let r = parse_reply("```markdown\n# T\n\nbody\n\n```rust\nlet x = 1;\n```\n```").unwrap();
        assert_eq!(r, reply(Some("T"), "body\n\n```rust\nlet x = 1;\n```"));
        let r = parse_reply("```\n# T\nbody\n```").unwrap();
        assert_eq!(r, reply(Some("T"), "body"));
    }

    #[test]
    fn plain_fence_with_inner_fences_is_kept() {
        let raw = "```\na\n```\n\ntext\n\n```\nb\n```";
        assert_eq!(parse_reply(raw).unwrap().body, raw);
    }

    #[test]
    fn python_block_reply_is_kept() {
        let raw = "```python\nprint(1)\n```";
        assert_eq!(parse_reply(raw).unwrap().body, raw);
    }

    #[test]
    fn headings_inside_fenced_code_are_just_text() {
        // Nothing is parsed, so `# ` inside code is fine.
        let raw = "# T\n\n```sh\n# comment\n## also\n```";
        assert_eq!(
            parse_reply(raw).unwrap(),
            reply(Some("T"), "```sh\n# comment\n## also\n```")
        );
    }

    // --- is_raw_note ---

    #[test]
    fn raw_new_and_old_shapes() {
        assert!(crate::is_raw_note(RAW));
        let new_shape = format!("# T\n\n{PROV}\nok\n\n[Transcript](.transcripts/x.txt)\n");
        assert!(!crate::is_raw_note(&new_shape));
        let old_shape = "# T\n\n## Summary\nok\n\n## Transcript\n\nwords\n";
        assert!(!crate::is_raw_note(old_shape));
        let cleaned_without_summary =
            format!("# T\n\n{PROV}\nfree text\n\n## Transcript\n\nwords\n");
        assert!(!crate::is_raw_note(&cleaned_without_summary));
    }

    // --- link ---

    #[test]
    fn link_line_text_and_root_target() {
        let (dir, note) = vault();
        let target = link_target(dir.path(), &note, "2026-09-25-123000-a3f2");
        assert_eq!(target, ".transcripts/2026-09-25-123000-a3f2.txt");
        assert_eq!(
            link_line("2026-09-25 14:30 \u{b7} 6:30", &target),
            "[Transcript \u{b7} 2026-09-25 14:30 \u{b7} 6:30](.transcripts/2026-09-25-123000-a3f2.txt)"
        );
        assert_eq!(
            link_line("", &target),
            "[Transcript](.transcripts/2026-09-25-123000-a3f2.txt)"
        );
    }

    #[test]
    fn folder_notes_link_up_one_level_per_folder() {
        let root = Path::new("/v");
        assert_eq!(
            link_target(root, Path::new("/v/work/a.md"), "a"),
            "../.transcripts/a.txt"
        );
        assert_eq!(
            link_target(root, Path::new("/v/work/deep/a.md"), "a"),
            "../../.transcripts/a.txt"
        );
    }

    #[test]
    fn link_target_encodes_spaces_and_parens() {
        let t = link_target(
            Path::new("/v"),
            Path::new("/v/my idea (2).md"),
            "my idea (2)",
        );
        assert_eq!(t, ".transcripts/my%20idea%20%282%29.txt");
        let line = link_line("", &t);
        let link = find_transcript_link(&format!("# x\n\n{line}\n")).unwrap();
        assert_eq!(link.stem, "my idea (2)");
    }

    #[test]
    fn stem_round_trips_through_the_url() {
        for stem in ["a", "a b", "x(1)", "50%", "%20"] {
            let t = link_target(
                Path::new("/v"),
                &Path::new("/v").join(format!("{stem}.md")),
                stem,
            );
            assert_eq!(
                transcript_stem_from_url(&t).as_deref(),
                Some(stem),
                "{stem}"
            );
        }
    }

    #[test]
    fn only_transcript_urls_resolve() {
        assert_eq!(
            transcript_stem_from_url("../.transcripts/a.txt").as_deref(),
            Some("a")
        );
        assert_eq!(
            transcript_stem_from_url(".transcripts/a.txt").as_deref(),
            Some("a")
        );
        assert_eq!(
            transcript_stem_from_url("https://x.io/.transcripts/a.txt"),
            None
        );
        assert_eq!(transcript_stem_from_url("notes/a.txt"), None);
        assert_eq!(transcript_stem_from_url(".transcripts/a.md"), None);
    }

    #[test]
    fn link_is_found_only_as_the_last_line() {
        let body = "# T\n\nok\n\n[Transcript \u{b7} h](.transcripts/s.txt)\n\n";
        let link = find_transcript_link(body).unwrap();
        assert_eq!((link.header.as_str(), link.stem.as_str()), ("h", "s"));
        assert_eq!(&body[link.start..link.start + 1], "[");
        let typed_below =
            find_transcript_link("[Transcript](.transcripts/s.txt)\n\nmore\n").unwrap();
        assert_eq!((typed_below.start, typed_below.stem.as_str()), (0, "s"));
        assert!(find_transcript_link("# T\n\n[Notes](.transcripts/s.txt)\n").is_none());
        assert!(is_transcript_link_line(
            "  [Transcript](../.transcripts/s.txt) "
        ));
        assert!(!is_transcript_link_line(
            "[Transcript](https://example.com)"
        ));
    }

    #[test]
    fn relink_rewrites_only_the_prefix() {
        let body = "# T\n\nok\n\n[Transcript \u{b7} h](.transcripts/s.txt)\n";
        let moved = relink_transcript(body, Path::new("/v"), Path::new("/v/work/s.md"));
        assert_eq!(
            moved,
            "# T\n\nok\n\n[Transcript \u{b7} h](../.transcripts/s.txt)\n"
        );
        assert_eq!(
            relink_transcript(&moved, Path::new("/v"), Path::new("/v/s.md")),
            body
        );
        assert_eq!(
            relink_transcript("plain", Path::new("/v"), Path::new("/v/s.md")),
            "plain"
        );
    }

    // --- source ---

    #[test]
    fn raw_source_splits_header_from_words() {
        let (dir, note) = vault();
        let s = processing_source(dir.path(), &note, RAW).unwrap();
        assert_eq!(s.shape, Shape::InNote);
        assert_eq!(s.header, "2026-09-25 14:30 \u{b7} 6:30");
        assert_eq!(s.spoken, "buy milk and call the dentist");
        assert_eq!(s.stem, "2026-09-25-123000-a3f2");
        assert_eq!(
            s.for_model(),
            "2026-09-25 14:30 \u{b7} 6:30\n\nbuy milk and call the dentist"
        );
    }

    #[test]
    fn inbox_header_counts_as_a_header() {
        let (dir, note) = vault();
        let body = "# Ramble 2026-09-25 14:30\n\n## Transcript\n\n2026-09-25 14:30 \u{b7} from memo.txt\n\nhello\n";
        let s = processing_source(dir.path(), &note, body).unwrap();
        assert_eq!(
            (s.header.as_str(), s.spoken.as_str()),
            ("2026-09-25 14:30 \u{b7} from memo.txt", "hello")
        );
    }

    #[test]
    fn section_without_header_is_all_words() {
        let (dir, note) = vault();
        let s =
            processing_source(dir.path(), &note, "# T\n\n## Transcript\n\njust words\n").unwrap();
        assert_eq!((s.header.as_str(), s.spoken.as_str()), ("", "just words"));
        assert_eq!(s.for_model(), "just words");
    }

    #[test]
    fn marker_or_failure_is_not_a_transcript() {
        let (dir, note) = vault();
        let waiting =
            crate::raw_note_body("Ramble 2026-09-25 14:30", "2026-09-25 14:30 \u{b7} 0:00");
        assert_eq!(
            processing_source(dir.path(), &note, &waiting),
            Err(CleanupError::NoTranscript)
        );
        let failed =
            "# T\n\n## Transcript\n\nh\n\nTranscription failed: boom. Retry: notataka transcribe x\n";
        assert_eq!(
            processing_source(dir.path(), &note, failed),
            Err(CleanupError::NoTranscript)
        );
        assert_eq!(
            processing_source(dir.path(), &note, "# T\n\nno transcript"),
            Err(CleanupError::NoTranscript)
        );
    }

    #[test]
    fn linked_source_reads_the_file() {
        let (dir, note) = vault();
        let tdir = dir.path().join(".transcripts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("s.txt"), "the words").unwrap();
        let body = format!("# T\n\n{PROV}\nok\n\n[Transcript \u{b7} h](.transcripts/s.txt)\n");
        let s = processing_source(dir.path(), &note, &body).unwrap();
        assert_eq!(
            s,
            Source {
                shape: Shape::Linked,
                header: "h".into(),
                spoken: "the words".into(),
                stem: "s".into()
            }
        );
    }

    #[test]
    fn linked_note_with_missing_file_is_an_error() {
        let (dir, note) = vault();
        let body = "# T\n\n[Transcript](.transcripts/gone.txt)\n";
        assert!(matches!(
            processing_source(dir.path(), &note, body),
            Err(CleanupError::Io(_))
        ));
    }

    #[test]
    fn linked_source_uses_the_latest_note_copy() {
        let (dir, note) = vault();
        let tdir = dir.path().join(".transcripts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(
            tdir.join("s.txt"),
            "voxtype words\n\n--- as it stood in the note, 2026-09-30 14:41 ---\n\ncorrected words\n",
        )
        .unwrap();
        let s = processing_source(
            dir.path(),
            &note,
            "# T\n\n[Transcript](.transcripts/s.txt)\n",
        )
        .unwrap();
        assert_eq!(s.spoken, "corrected words");
    }

    // --- transcript file ---

    fn now() -> chrono::DateTime<chrono::Local> {
        use chrono::TimeZone;
        chrono::Local
            .with_ymd_and_hms(2026, 9, 30, 14, 41, 0)
            .unwrap()
    }

    #[test]
    fn missing_file_is_written() {
        let (dir, note) = vault();
        ensure_transcript_file(dir.path(), &note, "hello", now()).unwrap();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "hello");
    }

    #[test]
    fn same_file_is_left_alone() {
        let (dir, note) = vault();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "hello\n").unwrap();
        ensure_transcript_file(dir.path(), &note, "hello", now()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello\n");
    }

    #[test]
    fn differing_file_gets_the_note_copy_appended() {
        let (dir, note) = vault();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "take two").unwrap();
        let spoken = "take one\n\n2026-09-25 14:40 \u{b7} 1:00\n\ntake two";
        ensure_transcript_file(dir.path(), &note, spoken, now()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("take two\n\n--- as it stood in the note, 2026-09-30 14:41 ---\n\n{spoken}\n")
        );
    }

    #[test]
    fn second_ensure_with_same_text_appends_nothing() {
        let (dir, note) = vault();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "voxtype").unwrap();
        ensure_transcript_file(dir.path(), &note, "fixed", now()).unwrap();
        let once = std::fs::read_to_string(&path).unwrap();
        ensure_transcript_file(dir.path(), &note, "fixed", now()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), once);
    }

    #[test]
    fn unreadable_file_is_an_error_and_untouched() {
        let (dir, note) = vault();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(ensure_transcript_file(dir.path(), &note, "x", now()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), vec![0xff, 0xfe]);
    }

    // --- building the note ---

    #[test]
    fn placeholder_title_is_replaced() {
        let (dir, note) = vault();
        let out = process_body(
            dir.path(),
            &note,
            RAW,
            &reply(Some("Errands"), "## Summary\nmilk"),
            PROV,
        )
        .unwrap();
        assert_eq!(
            out.text,
            format!("# Errands\n\n{PROV}\n## Summary\nmilk\n\n[Transcript \u{b7} 2026-09-25 14:30 \u{b7} 6:30](.transcripts/2026-09-25-123000-a3f2.txt)\n")
        );
        assert!(!out.reprocessed);
    }

    #[test]
    fn typed_title_and_text_are_kept() {
        let (dir, note) = vault();
        let body = "# Dentist\n\nremember the card\n\n## Transcript\n\nh\n\nwords\n";
        let out = process_body(dir.path(), &note, body, &reply(Some("Model"), "ok"), PROV).unwrap();
        assert_eq!(out.text, format!("# Dentist\n\nremember the card\n\n{PROV}\nok\n\n[Transcript](.transcripts/2026-09-25-123000-a3f2.txt)\n"));
    }

    #[test]
    fn placeholder_with_typed_text_below_still_gets_the_title() {
        let (dir, note) = vault();
        let body = "# Ramble 2026-09-25 14:30\n\nmy note\n\n## Transcript\n\nwords\n";
        let out = process_body(dir.path(), &note, body, &reply(Some("New"), "ok"), "").unwrap();
        assert_eq!(
            out.text,
            "# New\n\nmy note\n\nok\n\n[Transcript](.transcripts/2026-09-25-123000-a3f2.txt)\n"
        );
    }

    #[test]
    fn no_h1_and_nothing_typed_gets_the_model_title() {
        let (dir, note) = vault();
        let out = process_body(
            dir.path(),
            &note,
            "## Transcript\n\nwords\n",
            &reply(Some("T"), "ok"),
            "",
        )
        .unwrap();
        assert_eq!(
            out.text,
            "# T\n\nok\n\n[Transcript](.transcripts/2026-09-25-123000-a3f2.txt)\n"
        );
    }

    #[test]
    fn folder_note_links_up() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        let note = dir.path().join("work/s.md");
        let out = process_body(dir.path(), &note, RAW, &reply(None, "ok"), "").unwrap();
        assert!(
            out.text.ends_with("](../.transcripts/s.txt)\n"),
            "{}",
            out.text
        );
    }

    #[test]
    fn processing_writes_the_transcript_file() {
        let (dir, note) = vault();
        process_body(dir.path(), &note, RAW, &reply(None, "ok"), PROV).unwrap();
        let path = crate::transcribe::transcript_path(dir.path(), &note);
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "buy milk and call the dentist"
        );
    }

    #[test]
    fn old_shape_output_is_replaced_by_the_new_shape() {
        let (dir, note) = vault();
        let body = "# T\n\nmine\n\n<!-- cleanup: ollama 2026-09-20 10:00 -->\n## Summary\nold\n\n## Actions\n- [ ] x\n\n## Transcript\n\nh\n\nwords\n";
        let out = process_body(dir.path(), &note, body, &reply(None, "new"), PROV).unwrap();
        assert_eq!(out.text, format!("# T\n\nmine\n\n{PROV}\nnew\n\n[Transcript](.transcripts/2026-09-25-123000-a3f2.txt)\n"));
    }

    #[test]
    fn reprocess_replaces_only_the_agent_region() {
        let (dir, note) = vault();
        let tdir = dir.path().join(".transcripts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("2026-09-25-123000-a3f2.txt"), "words").unwrap();
        let body = format!("# T\n\nmine\n\n{PROV}\nold reply\n\nmore old\n\n[Transcript \u{b7} h](.transcripts/2026-09-25-123000-a3f2.txt)\n");
        let new_prov = "<!-- cleanup: ollama 2026-10-01 09:00 -->";
        let out = process_body(
            dir.path(),
            &note,
            &body,
            &reply(Some("Ignored"), "new reply"),
            new_prov,
        )
        .unwrap();
        assert_eq!(out.text, format!("# T\n\nmine\n\n{new_prov}\nnew reply\n\n[Transcript \u{b7} h](.transcripts/2026-09-25-123000-a3f2.txt)\n"));
        assert!(out.reprocessed);
    }

    #[test]
    fn reprocess_without_provenance_keeps_everything_above() {
        let (dir, note) = vault();
        let tdir = dir.path().join(".transcripts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("s.txt"), "words").unwrap();
        let body = "# T\n\nold reply I edited\n\n[Transcript](.transcripts/s.txt)\n";
        let out = process_body(dir.path(), &note, body, &reply(None, "new"), PROV).unwrap();
        assert_eq!(
            out.text,
            format!(
                "# T\n\nold reply I edited\n\n{PROV}\nnew\n\n[Transcript](.transcripts/s.txt)\n"
            )
        );
    }

    #[test]
    fn process_note_file_writes_the_new_shape() {
        let (dir, note) = vault();
        std::fs::write(&note, RAW).unwrap();
        process_note_file_with(dir.path(), &note, "cli:claude", |input| {
            assert_eq!(
                input,
                "2026-09-25 14:30 \u{b7} 6:30\n\nbuy milk and call the dentist"
            );
            Ok("```markdown\n# Errands\n\n- [ ] milk\n```".into())
        })
        .unwrap();
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(
            text.starts_with("# Errands\n\n<!-- cleanup: cli:claude "),
            "{text}"
        );
        assert!(text.contains(" -->\n- [ ] milk\n\n[Transcript \u{b7} 2026-09-25 14:30 \u{b7} 6:30](.transcripts/2026-09-25-123000-a3f2.txt)\n"));
        assert!(!text.contains("## Transcript"));
    }

    #[test]
    fn provider_failure_leaves_note_and_files_alone() {
        let (dir, note) = vault();
        std::fs::write(&note, RAW).unwrap();
        let err = process_note_file_with(dir.path(), &note, "ollama", |_| {
            Err(CleanupError::Endpoint("down".into()))
        });
        assert_eq!(err, Err(CleanupError::Endpoint("down".into())));
        assert_eq!(std::fs::read_to_string(&note).unwrap(), RAW);
        assert!(!crate::transcribe::transcript_path(dir.path(), &note).exists());
    }

    #[test]
    fn empty_reply_leaves_note_alone() {
        let (dir, note) = vault();
        std::fs::write(&note, RAW).unwrap();
        assert!(process_note_file_with(dir.path(), &note, "ollama", |_| Ok("  ".into())).is_err());
        assert_eq!(std::fs::read_to_string(&note).unwrap(), RAW);
    }

    #[test]
    fn failure_leaves_no_partial_result() {
        let (dir, note) = vault();
        let body = "# T\n\n[Transcript](.transcripts/missing.txt)\n";
        assert!(process_body(dir.path(), &note, body, &reply(None, "x"), PROV).is_err());
    }

    // --- review fixes ---

    fn linked_vault(words: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let (dir, note) = vault();
        let tdir = dir.path().join(".transcripts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("2026-09-25-123000-a3f2.txt"), words).unwrap();
        (dir, note)
    }

    const LINK: &str = "[Transcript \u{b7} h](.transcripts/2026-09-25-123000-a3f2.txt)";

    #[test]
    fn text_below_the_link_still_counts_as_linked() {
        let (dir, note) = linked_vault("words");
        let body = format!("# T\n\n{PROV}\nold\n\n{LINK}\none more thought\n");
        let s = processing_source(dir.path(), &note, &body).unwrap();
        assert_eq!((s.shape, s.spoken.as_str()), (Shape::Linked, "words"));
    }

    #[test]
    fn reprocess_keeps_text_typed_below_the_link() {
        let (dir, note) = linked_vault("words");
        let body = format!("# T\n\n{PROV}\nold\n\n{LINK}\none more thought\n");
        let out = process_body(dir.path(), &note, &body, &reply(None, "new"), PROV).unwrap();
        assert_eq!(
            out.text,
            format!("# T\n\n{PROV}\nnew\n\n{LINK}\n\none more thought\n")
        );
    }

    #[test]
    fn relink_keeps_text_below_the_link() {
        let body = "# T\n\nok\n\n[Transcript](.transcripts/s.txt)\nlater\n";
        let moved = relink_transcript(body, Path::new("/v"), Path::new("/v/work/s.md"));
        assert_eq!(
            moved,
            "# T\n\nok\n\n[Transcript](../.transcripts/s.txt)\nlater\n"
        );
    }

    #[test]
    fn reply_with_a_transcript_heading_reprocesses_as_linked() {
        let (dir, note) = linked_vault("buy milk");
        let body = format!(
            "# T\n\n{PROV}\n## Summary\nmilk\n\n## Transcript\n\nbuy milk echoed\n\n{LINK}\n"
        );
        let s = processing_source(dir.path(), &note, &body).unwrap();
        assert_eq!((s.shape, s.header.as_str()), (Shape::Linked, "h"));
        let out = process_body(dir.path(), &note, &body, &reply(None, "new"), PROV).unwrap();
        assert_eq!(out.text, format!("# T\n\n{PROV}\nnew\n\n{LINK}\n"));
        let file = dir.path().join(".transcripts/2026-09-25-123000-a3f2.txt");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "buy milk");
    }

    #[test]
    fn typed_headings_in_a_raw_note_survive_processing() {
        let (dir, note) = vault();
        let body = "# Ramble 2026-09-25 14:30\n\n## Actions\n\n- [ ] call mom\n\n## Ideas\n\nsell the bike\n\n## Transcript\n\nwords\n";
        let out = process_body(dir.path(), &note, body, &reply(None, "ok"), "").unwrap();
        assert!(out.text.contains("- [ ] call mom"), "{}", out.text);
        assert!(out.text.contains("sell the bike"), "{}", out.text);
    }
}
