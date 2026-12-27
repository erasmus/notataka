use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use crate::recorder::note_stem;

pub fn transcript_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".transcripts")
}

pub fn transcript_path(vault_root: &Path, note_path: &Path) -> PathBuf {
    let stem = note_stem(note_path).unwrap_or("note");
    transcript_dir(vault_root).join(format!("{stem}.txt"))
}

/// `.audio/.jobs/<stem>.pid` holds the pid of the process that will
/// transcribe that note, and the note's vault-relative path, so another Notataka
/// process can tell a live `Transcribing…` from one a crash left behind.
pub fn job_pid_path(vault_root: &Path, note_path: &Path) -> PathBuf {
    let stem = note_stem(note_path).unwrap_or("note");
    crate::recorder::audio_dir(vault_root)
        .join(".jobs")
        .join(format!("{stem}.pid"))
}

fn job_owner(vault_root: &Path, note_path: &Path) -> String {
    crate::paths::vault_relative(vault_root, note_path)
        .unwrap_or_else(|| note_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// Marks this process as the one that will transcribe `note_path`. Written
/// when an import writes the marker, so a note queued behind another
/// transcribe also counts as in flight, and again when its job starts.
pub fn claim_transcribe(vault_root: &Path, note_path: &Path) -> io::Result<()> {
    let file = job_pid_path(vault_root, note_path);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let pid = std::process::id();
    std::fs::write(
        &file,
        format!(
            "{pid}\n{}\n{}\n",
            job_owner(vault_root, note_path),
            process_start_time(pid).unwrap_or_default()
        ),
    )
}

/// When the process started, in clock ticks since boot: field 22 of
/// `/proc/<pid>/stat`. A pid alone says little after a crash or a reboot,
/// when the number belongs to some other program; pid plus start
/// time names one process.
fn process_start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name (field 2) may hold spaces and brackets: count from the last `)`.
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19)?.parse().ok()
}

/// The process the pid file names is still that process. A file without a
/// start time (written by an older Notataka) counts only if the pid is a `notataka`.
fn same_process(pid: u32, started: Option<u64>) -> bool {
    match started {
        Some(started) => process_start_time(pid) == Some(started),
        None => std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .is_ok_and(|comm| comm.trim() == "notataka"),
    }
}

/// A live process has claimed the transcribe of this note.
pub fn transcribe_in_flight(vault_root: &Path, note_path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(job_pid_path(vault_root, note_path)) else {
        return false;
    };
    let mut lines = text.lines();
    let pid = lines.next().and_then(|p| p.trim().parse::<u32>().ok());
    let owner = lines.next().map(str::trim);
    // A note elsewhere with the same stem has its own job, not this one.
    if owner.is_some_and(|o| o != job_owner(vault_root, note_path)) {
        return false;
    }
    let started = lines.next().and_then(|s| s.trim().parse::<u64>().ok());
    pid.is_some_and(|pid| same_process(pid, started))
}

/// Notes left at `Transcribing…` with no transcribe running anywhere: Notataka
/// was killed between the take and its words. The marker becomes the retry
/// line, so the note says what happened and cleanup is offered again once
/// it is retried. Run at GUI start, before any job of this process.
/// Returns the notes rewritten.
pub fn recover_orphan_markers(vault: &crate::vault::Vault) -> io::Result<Vec<PathBuf>> {
    let mut recovered = Vec::new();
    for note in vault.list()? {
        let Ok(body) = std::fs::read_to_string(&note.path) else {
            continue;
        };
        let marker = crate::raw::TRANSCRIBING_MARKER;
        if !body.lines().any(|l| l.trim() == marker)
            || transcribe_in_flight(vault.root(), &note.path)
        {
            continue;
        }
        let reason = "Notataka stopped before the words landed";
        let line = if crate::recorder::audio_path(vault.root(), &note.path).exists() {
            crate::raw::transcribe_failed_body_line(reason, &note.path)
        } else {
            crate::raw::transcribe_lost_body_line(&format!(
                "{reason}, and the recording is missing"
            ))
        };
        crate::vault::write_atomic(&note.path, &body.replacen(marker, &line, 1))?;
        recovered.push(note.path);
    }
    Ok(recovered)
}

pub fn voxtype_program() -> &'static str {
    "voxtype"
}

pub fn voxtype_prefix_args() -> Vec<String> {
    vec!["-q".to_string(), "transcribe".to_string()]
}

pub fn keep_transcript(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_stop = trimmed.trim_end_matches(['.', '!', '?']).trim();
    if without_stop.eq_ignore_ascii_case("thank you") {
        return None;
    }
    Some(trimmed)
}

pub fn extract_voxtype_transcript(stdout: &str) -> String {
    let stripped = strip_ansi(stdout);
    let mut body = String::new();
    let mut skipping_header = true;
    for line in stripped.lines() {
        if skipping_header {
            if line.trim().is_empty() || is_voxtype_progress_line(line) {
                continue;
            }
            skipping_header = false;
        }
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(line);
    }
    body.trim().to_string()
}

fn is_voxtype_progress_line(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("Loading audio file:")
        || t.starts_with("Audio format:")
        || (t.starts_with("Processing ") && t.contains("sample"))
        || is_tracing_log_line(t)
}

fn is_tracing_log_line(line: &str) -> bool {
    let Some((ts, rest)) = line.split_once(' ') else {
        return false;
    };
    if !ts.contains('T') || !ts.ends_with('Z') {
        return false;
    }
    let rest = rest.trim_start();
    rest.starts_with("INFO ")
        || rest.starts_with("WARN ")
        || rest.starts_with("DEBUG ")
        || rest.starts_with("ERROR ")
        || rest.starts_with("TRACE ")
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            while i < bytes.len() {
                let c = bytes[i];
                i += 1;
                if (0x40..=0x7e).contains(&c) {
                    break;
                }
            }
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn voxtype_on_path(path_like: impl AsRef<std::ffi::OsStr>) -> bool {
    executable_on_path(path_like, "voxtype")
}

pub fn pw_record_on_path(path_like: impl AsRef<std::ffi::OsStr>) -> bool {
    executable_on_path(path_like, "pw-record")
}

pub fn record_available_on_path(path_like: impl AsRef<std::ffi::OsStr>) -> bool {
    let path = path_like.as_ref();
    voxtype_on_path(path) && pw_record_on_path(path)
}

pub fn executable_on_path(path_like: impl AsRef<std::ffi::OsStr>, name: &str) -> bool {
    let Some(path) = path_like.as_ref().to_str() else {
        return false;
    };
    if path.is_empty() {
        return false;
    }
    path.split(':')
        .any(|dir| !dir.is_empty() && is_executable(&Path::new(dir).join(name)))
}

pub fn voxtype_available() -> bool {
    std::env::var_os("PATH")
        .map(|p| voxtype_on_path(&p))
        .unwrap_or(false)
}

pub fn pw_record_available() -> bool {
    std::env::var_os("PATH")
        .map(|p| pw_record_on_path(&p))
        .unwrap_or(false)
}

pub fn record_available() -> bool {
    voxtype_available() && pw_record_available()
}

pub fn format_transcript_section(timestamp: &str, text: &str) -> String {
    format!("## Transcript\n\n{timestamp}\n\n{text}")
}

/// Land a finished transcript. If the `Transcribing…` marker is still in the
/// body, only that line is replaced, so anything the user typed around it
/// while waiting survives. Without the marker, fall back to replacing the
/// last take.
pub fn land_transcript(body: &str, header: &str, text: &str) -> String {
    if body.contains(crate::raw::TRANSCRIBING_MARKER) {
        body.replacen(crate::raw::TRANSCRIBING_MARKER, text, 1)
    } else {
        set_transcript(body, header, text)
    }
}

/// Byte offset of the first `## ` (or `# `) heading line in `text`, if any:
/// where the Transcript section ends and the user's own text goes on.
fn next_heading(text: &str) -> Option<usize> {
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("## ") || line.starts_with("# ") {
            return Some(pos);
        }
        pos += line.len();
    }
    None
}

/// Replace the last take under `## Transcript` (or the whole section body when
/// no take header is found), or append the section. The section ends at the
/// next heading: what the user wrote below it is kept.
pub fn set_transcript(body: &str, header: &str, text: &str) -> String {
    let section = format_transcript_section(header, text);
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        if is_transcript_heading(line) {
            let above = body[..pos].trim_end();
            let rest = &body[pos + line.len()..];
            let (rest, below) = match next_heading(rest) {
                Some(at) => (&rest[..at], rest[at..].trim_end()),
                None => (rest, ""),
            };
            let kept_takes = keep_earlier_takes(rest);
            let mut out = String::new();
            if !above.is_empty() {
                out.push_str(above);
                out.push_str("\n\n");
            }
            if kept_takes.is_empty() {
                out.push_str(&section);
            } else {
                out.push_str("## Transcript\n\n");
                out.push_str(kept_takes);
                out.push_str("\n\n");
                out.push_str(header);
                out.push_str("\n\n");
                out.push_str(text);
            }
            if !below.is_empty() {
                out.truncate(out.trim_end().len());
                out.push_str("\n\n");
                out.push_str(below);
                out.push('\n');
            }
            return out;
        }
        pos += line.len();
    }
    let above = body.trim_end();
    if above.is_empty() {
        section
    } else {
        format!("{above}\n\n{section}")
    }
}

/// `YYYY-MM-DD HH:MM` of the last take header in the body, if any.
fn last_take_timestamp(body: &str) -> Option<String> {
    body.lines()
        .rev()
        .map(|l| l.trim_end())
        .find(|l| is_take_header(l))
        .map(|l| l[..16].to_string())
}

/// Everything before the last take header line (`YYYY-MM-DD HH:MM…`), trimmed.
fn keep_earlier_takes(section_body: &str) -> &str {
    let mut pos = 0;
    let mut last_header: Option<usize> = None;
    let mut seen = 0;
    for line in section_body.split_inclusive('\n') {
        if is_take_header(line.trim_end_matches(['\n', '\r'])) {
            last_header = Some(pos);
            seen += 1;
        }
        pos += line.len();
    }
    match last_header {
        Some(at) if seen > 1 => section_body[..at].trim(),
        _ => "",
    }
}

/// The heading every ramble's words sit under.
pub const TRANSCRIPT_HEADING: &str = "## Transcript";

/// One line of a note is the transcript heading. Trailing spaces and the
/// line ending do not count. Every reader of the section asks this, so they
/// cannot disagree about which line it is.
pub(crate) fn is_transcript_heading(line: &str) -> bool {
    line.trim_end() == TRANSCRIPT_HEADING
}

/// Where the transcript section starts: the byte range of the *first*
/// heading line, its line ending included. Takes are written under that
/// one, so that is also the one that is folded, split off and previewed.
pub(crate) fn transcript_heading(body: &str) -> Option<(usize, usize)> {
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        if is_transcript_heading(line) {
            return Some((pos, pos + line.len()));
        }
        pos += line.len();
    }
    None
}

pub(crate) fn has_transcript_heading(body: &str) -> bool {
    transcript_heading(body).is_some()
}

/// Exactly `YYYY-MM-DD HH:MM`.
pub(crate) fn is_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 16
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
        && b[10] == b' '
        && b[11..13].iter().all(u8::is_ascii_digit)
        && b[13] == b':'
        && b[14..16].iter().all(u8::is_ascii_digit)
}

/// `6:30` or `1:06:30`.
fn is_length(text: &str) -> bool {
    text.contains(':') && text.bytes().all(|b| b.is_ascii_digit() || b == b':')
}

/// What follows the stamp in a take header: `Some("6:30")` for a ramble
/// (`2026-09-25 14:30 · 6:30`), `Some("from memo.txt")` for an Inbox import,
/// `Some("")` for a bare stamp, `None` for any other line. A spoken line
/// that merely starts with a date is not a header.
pub(crate) fn take_header_detail(line: &str) -> Option<&str> {
    let line = line.trim();
    if is_stamp(line) {
        return Some("");
    }
    let (stamp, detail) = line.split_once(" \u{b7} ")?;
    let detail = detail.trim();
    (is_stamp(stamp) && (is_length(detail) || detail.starts_with("from "))).then_some(detail)
}

pub(crate) fn is_take_header(line: &str) -> bool {
    take_header_detail(line).is_some()
}

/// Headless: run the chunked transcribe on the note's WAV and rewrite the note.
pub fn transcribe_note_blocking(vault_root: &Path, note_path: &Path) -> io::Result<String> {
    transcribe_note_blocking_with(
        vault_root,
        note_path,
        voxtype_program(),
        &voxtype_prefix_args(),
    )
}

pub fn transcribe_note_blocking_with(
    vault_root: &Path,
    note_path: &Path,
    program: &str,
    prefix_args: &[String],
) -> io::Result<String> {
    if let Ok(existing) = std::fs::read_to_string(note_path) {
        if let Some(link) = crate::process::find_transcript_link(&existing) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "this note was processed; its transcript is kept in .transcripts/{}.txt and is not rewritten",
                    link.stem
                ),
            ));
        }
    }
    let wav = crate::recorder::audio_path(vault_root, note_path);
    if !wav.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no recording for {}", note_path.display()),
        ));
    }
    let mut job = TranscribeJob::start_with(vault_root, note_path, &wav, program, prefix_args)?;
    let result = loop {
        if let Some(result) = job.try_reap() {
            break result;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    if !result.ok {
        return Err(io::Error::other(result.message));
    }
    if result.text.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transcription is empty; note left unchanged",
        ));
    }
    let duration = crate::chunk::wav_duration(&wav).unwrap_or_default();
    // A note we cannot read is a note we must not rewrite.
    let existing = std::fs::read_to_string(note_path)?;
    // A retry keeps the take's original start time; only the length is refreshed.
    let started = last_take_timestamp(&existing).unwrap_or_else(transcript_timestamp_now);
    let header = transcript_header(&started, duration);
    let updated = set_transcript(&existing, &header, &result.text);
    crate::vault::write_atomic(note_path, &updated)?;
    Ok(result.text)
}

/// Header line under `## Transcript`: start time and take length.
pub fn transcript_header(timestamp: &str, duration: std::time::Duration) -> String {
    format!(
        "{timestamp} · {}",
        crate::recorder::format_elapsed(duration)
    )
}

pub fn format_transcript_timestamp(now: chrono::DateTime<chrono::Local>) -> String {
    now.format("%Y-%m-%d %H:%M").to_string()
}

pub fn transcript_timestamp_now() -> String {
    format_transcript_timestamp(chrono::Local::now())
}

/// The part of a note the editor may fold away: everything after the
/// `## Transcript` heading line. Bytes. Display only; the file is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFold {
    /// Start of the `## Transcript` line.
    pub heading: usize,
    /// First byte after the heading line (its newline included).
    pub body_start: usize,
    pub end: usize,
    /// Tooltip for the fold control, e.g. `Transcript · 6:30` or `· 2 takes`.
    pub label: String,
}

/// `None` while there is nothing to fold: no transcript section, an empty
/// one, or one still waiting for its words (`Transcribing…`).
pub fn transcript_fold(text: &str) -> Option<TranscriptFold> {
    let (heading, body_start) = transcript_heading(text)?;
    let body = &text[body_start..];
    if body.trim().is_empty() || body.contains(crate::raw::TRANSCRIBING_MARKER) {
        return None;
    }
    // Take header lines with a length, like `2026-09-25 14:30 · 6:30`.
    let takes: Vec<&str> = body
        .lines()
        .filter_map(take_header_detail)
        .filter(|detail| is_length(detail))
        .collect();
    let label = match takes.as_slice() {
        [] => "Transcript".to_string(),
        [one] => format!("Transcript · {one}"),
        many => format!("Transcript · {} takes", many.len()),
    };
    Some(TranscriptFold {
        heading,
        body_start,
        end: text.len(),
        label,
    })
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = path.metadata() else {
            return false;
        };
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscribeResult {
    pub ok: bool,
    pub cancelled: bool,
    pub message: String,
    pub text: String,
    pub transcript_path: PathBuf,
}

pub struct TranscribeJob {
    rx: Receiver<TranscribeResult>,
    cancel: Arc<AtomicBool>,
    current_pid: Arc<Mutex<Option<u32>>>,
    transcript_path: PathBuf,
    requested_cancel: bool,
    finished: bool,
}

impl TranscribeJob {
    pub fn start(vault_root: &Path, note_path: &Path, wav_path: &Path) -> io::Result<Self> {
        Self::start_with(
            vault_root,
            note_path,
            wav_path,
            voxtype_program(),
            &voxtype_prefix_args(),
        )
    }

    /// Runs `program prefix_args… <piece.wav>` once per ~60 s piece of `wav_path`
    /// on a worker thread and joins the texts.
    pub fn start_with(
        vault_root: &Path,
        note_path: &Path,
        wav_path: &Path,
        program: &str,
        prefix_args: &[String],
    ) -> io::Result<Self> {
        let transcript_path = transcript_path(vault_root, note_path);
        let pieces_dir = crate::chunk::chunk_dir(vault_root, note_path);
        claim_transcribe(vault_root, note_path)?;
        let pid_file = job_pid_path(vault_root, note_path);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let current_pid = Arc::new(Mutex::new(None));
        let worker = Worker {
            wav: wav_path.to_path_buf(),
            pieces_dir,
            transcript_path: transcript_path.clone(),
            program: program.to_string(),
            prefix_args: prefix_args.to_vec(),
            cancel: cancel.clone(),
            current_pid: current_pid.clone(),
        };
        std::thread::spawn(move || {
            let result = worker.run();
            let _ = std::fs::remove_file(&pid_file);
            let _ = tx.send(result);
        });
        Ok(Self {
            rx,
            cancel,
            current_pid,
            transcript_path,
            requested_cancel: false,
            finished: false,
        })
    }

    pub fn is_running(&self) -> bool {
        !self.finished
    }

    pub fn cancel_requested(&self) -> bool {
        self.requested_cancel
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn interrupt(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.requested_cancel = true;
        // Flag and pid change under the same lock as the worker's spawn, so a
        // cancel cannot slip between "flag checked" and "pid stored".
        let guard = self.current_pid.lock().unwrap();
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = *guard {
            crate::signals::interrupt(pid)?;
        }
        Ok(())
    }

    pub fn cancel(&mut self) -> io::Result<()> {
        self.interrupt()
    }

    /// The result, once: `None` while the worker is still busy.
    pub fn try_reap(&mut self) -> Option<TranscribeResult> {
        if self.finished {
            return None;
        }
        match self.rx.try_recv() {
            Ok(mut result) => {
                self.finished = true;
                result.transcript_path = self.transcript_path.clone();
                if self.requested_cancel {
                    result.cancelled = true;
                    result.ok = false;
                    if result.message.is_empty() {
                        result.message = "cancelled".to_string();
                    }
                }
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.finished = true;
                Some(TranscribeResult {
                    ok: false,
                    cancelled: self.requested_cancel,
                    message: "transcribe worker dropped".to_string(),
                    text: String::new(),
                    transcript_path: self.transcript_path.clone(),
                })
            }
        }
    }
}

impl Drop for TranscribeJob {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.interrupt();
        }
    }
}

struct Worker {
    wav: PathBuf,
    pieces_dir: PathBuf,
    transcript_path: PathBuf,
    program: String,
    prefix_args: Vec<String>,
    cancel: Arc<AtomicBool>,
    current_pid: Arc<Mutex<Option<u32>>>,
}

impl Worker {
    fn result(&self, ok: bool, cancelled: bool, message: String, text: String) -> TranscribeResult {
        TranscribeResult {
            ok,
            cancelled,
            message,
            text,
            transcript_path: self.transcript_path.clone(),
        }
    }

    fn cancelled(&self) -> TranscribeResult {
        let _ = std::fs::remove_dir_all(&self.pieces_dir);
        self.result(false, true, "cancelled".to_string(), String::new())
    }

    fn run(&self) -> TranscribeResult {
        let pieces = match crate::chunk::split_wav(&self.wav, &self.pieces_dir) {
            Ok(p) => p,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&self.pieces_dir);
                return self.result(false, false, err.to_string(), String::new());
            }
        };
        let mut texts: Vec<String> = Vec::with_capacity(pieces.len());
        for piece in &pieces {
            if self.cancel.load(Ordering::SeqCst) {
                return self.cancelled();
            }
            match self.run_piece(piece) {
                Ok(text) => {
                    if let Some(kept) = keep_transcript(&text) {
                        texts.push(kept.to_string());
                    }
                }
                Err(message) => {
                    if self.cancel.load(Ordering::SeqCst) {
                        return self.cancelled();
                    }
                    // A retry splits the WAV again, so the pieces go on every
                    // exit: a failed long take left a full copy behind.
                    let _ = std::fs::remove_dir_all(&self.pieces_dir);
                    // The pieces already done go back with the failure.
                    return self.result(false, false, message, joined_text(&texts));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.pieces_dir);
        let text = joined_text(&texts);
        if text.is_empty() {
            return self.result(true, false, String::new(), text);
        }
        if let Some(parent) = self.transcript_path.parent() {
            if let Err(err) = crate::vault::create_private_dir(parent) {
                return self.result(false, false, err.to_string(), text);
            }
        }
        if let Err(err) = crate::vault::write_private(&self.transcript_path, &text) {
            return self.result(false, false, err.to_string(), text);
        }
        self.result(true, false, String::new(), text)
    }

    fn run_piece(&self, piece: &Path) -> Result<String, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.prefix_args)
            .arg(piece)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                cmd.pre_exec(crate::signals::stop_with_parent);
            }
        }
        let child = {
            let mut slot = self.current_pid.lock().unwrap();
            let child = cmd.spawn().map_err(|e| format!("{}: {e}", self.program))?;
            *slot = Some(child.id());
            if self.cancel.load(Ordering::SeqCst) {
                let _ = crate::signals::interrupt(child.id());
            }
            child
        };
        let output = child.wait_with_output();
        *self.current_pid.lock().unwrap() = None;
        let output = output.map_err(|e| e.to_string())?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("{} exited unsuccessfully ({})", self.program, output.status)
            } else {
                stderr
            });
        }
        Ok(extract_voxtype_transcript(&String::from_utf8_lossy(
            &output.stdout,
        )))
    }
}

fn joined_text(texts: &[String]) -> String {
    let joined = crate::chunk::collapse_repeats(&texts.join(" "));
    keep_transcript(&joined).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_failed_transcribe_leaves_no_wav_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let args = vec!["-c".into(), "echo boom >&2; exit 1".into(), "fake".into()];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        let result = wait_result(&mut job);
        assert!(!result.ok);
        assert!(!crate::chunk::chunk_dir(dir.path(), &note).exists());
    }

    /// A pid that now belongs to another program is not our job.
    #[test]
    fn a_recycled_pid_does_not_count_as_a_transcribe_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let file = job_pid_path(dir.path(), &note);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let owner = "2026-01-01-000000-abcd.md";
        // pid 1 is alive on every system, and is not the job.
        std::fs::write(&file, format!("1\n{owner}\n")).unwrap();
        assert!(!transcribe_in_flight(dir.path(), &note));
        // Our own pid with a start time that is not ours: recycled.
        let me = std::process::id();
        std::fs::write(&file, format!("{me}\n{owner}\n1\n")).unwrap();
        assert!(!transcribe_in_flight(dir.path(), &note));
        // The real claim is recognised.
        claim_transcribe(dir.path(), &note).unwrap();
        assert!(transcribe_in_flight(dir.path(), &note));
        assert!(process_start_time(me).is_some());
    }

    /// Only the take is replaced; a later section of the user's stays.
    #[test]
    fn set_transcript_keeps_what_is_written_below_the_section() {
        let body = "# Ramble\n\n## Transcript\n\n2026-09-15 18:00 · 0:10\n\nold words\n\n## My notes\n\nkeep this\n\n### sub\n\nand this\n";
        let out = set_transcript(body, "2026-09-15 18:00 · 0:12", "new words");
        assert_eq!(
            out,
            "# Ramble\n\n## Transcript\n\n2026-09-15 18:00 · 0:12\n\nnew words\n\n## My notes\n\nkeep this\n\n### sub\n\nand this\n"
        );
    }

    #[test]
    fn set_transcript_keeps_earlier_takes_and_the_text_below() {
        let body = "## Transcript\n\n2026-09-15 18:00 · 0:10\n\nfirst\n\n2026-09-15 19:00 · 0:10\n\nsecond\n\n## After\n\ntail\n";
        let out = set_transcript(body, "2026-09-15 19:00 · 0:11", "second again");
        assert_eq!(
            out,
            "## Transcript\n\n2026-09-15 18:00 · 0:10\n\nfirst\n\n2026-09-15 19:00 · 0:11\n\nsecond again\n\n## After\n\ntail\n"
        );
    }

    #[test]
    fn land_transcript_without_the_marker_keeps_the_text_below() {
        let body = "## Transcript\n\n2026-09-15 18:00 · 0:10\n\n## Mine\n\nx\n";
        let out = land_transcript(body, "2026-09-15 18:00 · 0:10", "words");
        assert!(out.ends_with("words\n\n## Mine\n\nx\n"), "{out:?}");
    }

    use super::*;

    #[test]
    fn fold_covers_the_body_after_the_heading_once_the_words_landed() {
        let note = "# T\n\n## Summary\ns\n\n## Transcript\n\n2026-09-25 14:30 · 6:30\n\nhello\n";
        let fold = transcript_fold(note).unwrap();
        assert_eq!(&note[fold.heading..fold.body_start], "## Transcript\n");
        assert_eq!(
            &note[fold.body_start..fold.end],
            "\n2026-09-25 14:30 · 6:30\n\nhello\n"
        );
        assert_eq!(fold.label, "Transcript · 6:30");
    }

    #[test]
    fn nothing_to_fold_while_transcribing_or_without_a_transcript() {
        assert_eq!(transcript_fold("just a note\n"), None);
        assert_eq!(transcript_fold("## Transcript\n\n"), None);
        let waiting = "## Transcript\n\n2026-09-25 14:30 · 0:00\n\nTranscribing…\n";
        assert_eq!(transcript_fold(waiting), None);
    }

    #[test]
    fn fold_label_counts_takes() {
        let note = "## Transcript\n\n2026-09-25 14:30 · 1:00\n\na\n\n2026-09-25 15:00 · 2:00\n\nb";
        assert_eq!(transcript_fold(note).unwrap().label, "Transcript · 2 takes");
        let bare = "## Transcript\n\nno header here";
        assert_eq!(transcript_fold(bare).unwrap().label, "Transcript");
    }
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn transcript_dir_is_dot_transcripts_under_vault() {
        assert_eq!(
            transcript_dir(Path::new("/home/u/Notes")),
            PathBuf::from("/home/u/Notes/.transcripts")
        );
    }

    #[test]
    fn transcript_path_joins_stem_txt() {
        assert_eq!(
            transcript_path(
                Path::new("/Notes"),
                Path::new("/Notes/2026-09-14-190831-a3f2.md")
            ),
            PathBuf::from("/Notes/.transcripts/2026-09-14-190831-a3f2.txt")
        );
    }

    #[test]
    fn transcript_path_uses_filename_not_parent_dirs() {
        assert_eq!(
            transcript_path(Path::new("/Notes"), Path::new("/Notes/projects/idea.md")),
            PathBuf::from("/Notes/.transcripts/idea.txt")
        );
    }

    #[test]
    fn voxtype_program_is_voxtype() {
        assert_eq!(voxtype_program(), "voxtype");
    }

    #[test]
    fn extract_voxtype_transcript_keeps_plain_stdout() {
        assert_eq!(
            extract_voxtype_transcript("hello from stdout"),
            "hello from stdout"
        );
    }

    #[test]
    fn extract_voxtype_transcript_drops_progress_and_info_logs() {
        let stdout = "Loading audio file: \"/Notes/.audio/n.wav\"\n\
Audio format: 16000 Hz, 1 channel(s), Int\n\
Processing 52197 samples (3.26s)...\n\
\u{1b}[2m2026-09-15T11:11:21.572979Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m Using local whisper transcription mode\n\
\u{1b}[2m2026-09-15T11:11:22.754977Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m Transcription completed in 0.89s: \"Thank you.\"\n\
\n\
Thank you.\n";
        assert_eq!(extract_voxtype_transcript(stdout), "Thank you.");
    }

    #[test]
    fn keep_transcript_drops_empty_and_thank_you() {
        assert_eq!(keep_transcript(""), None);
        assert_eq!(keep_transcript("  \n"), None);
        assert_eq!(keep_transcript("Thank you."), None);
        assert_eq!(keep_transcript("Thank you"), None);
        assert_eq!(keep_transcript("thank you."), None);
        assert_eq!(keep_transcript("hello"), Some("hello"));
        assert_eq!(
            keep_transcript("Thank you for the update"),
            Some("Thank you for the update")
        );
    }

    #[test]
    fn extract_voxtype_transcript_keeps_multiline_speech() {
        let stdout = "Loading audio file: \"n.wav\"\n\
Audio format: 16000 Hz, 1 channel(s), Int\n\
Processing 10 samples (0.00s)...\n\
\n\
hello from the mic\n\
second line\n";
        assert_eq!(
            extract_voxtype_transcript(stdout),
            "hello from the mic\nsecond line"
        );
    }

    fn make_executable(dir: &Path, name: &str) -> PathBuf {
        let bin = dir.join(name);
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        let mut perms = std::fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).unwrap();
        bin
    }

    #[test]
    fn voxtype_on_path_finds_executable() {
        let dir = tempfile::tempdir().unwrap();
        make_executable(dir.path(), "voxtype");
        assert!(voxtype_on_path(dir.path()));
    }

    #[test]
    fn voxtype_on_path_false_for_empty_path() {
        assert!(!voxtype_on_path(""));
    }

    #[test]
    fn voxtype_on_path_false_when_dir_has_no_voxtype() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!voxtype_on_path(dir.path()));
    }

    #[test]
    fn voxtype_on_path_ignores_non_executable() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("voxtype");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        let mut perms = std::fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&bin, perms).unwrap();
        assert!(!voxtype_on_path(dir.path()));
    }

    #[test]
    fn voxtype_on_path_searches_colon_separated_dirs() {
        let missing = tempfile::tempdir().unwrap();
        let found = tempfile::tempdir().unwrap();
        make_executable(found.path(), "voxtype");
        let path = format!("{}:{}", missing.path().display(), found.path().display());
        assert!(voxtype_on_path(&path));
    }

    #[test]
    fn format_transcript_section_has_heading_timestamp_and_text() {
        assert_eq!(
            format_transcript_section("2026-09-14 22:00", "hello from voxtype"),
            "## Transcript\n\n2026-09-14 22:00\n\nhello from voxtype"
        );
    }

    #[test]
    fn format_transcript_timestamp_is_local_yyyy_mm_dd_hh_mm() {
        use chrono::TimeZone;
        let ts = chrono::Local
            .with_ymd_and_hms(2026, 9, 14, 22, 5, 9)
            .single()
            .expect("local datetime");
        assert_eq!(format_transcript_timestamp(ts), "2026-09-14 22:05");
    }

    fn short_wav(dir: &Path) -> PathBuf {
        let wav = dir.join("take.wav");
        let samples: Vec<i16> = (0..16000 * 2)
            .map(|i| if i % 40 < 20 { 500 } else { -500 })
            .collect();
        crate::chunk::write_pcm_s16(&wav, 16000, &samples).unwrap();
        wav
    }

    fn long_wav(dir: &Path, secs: usize) -> PathBuf {
        let wav = dir.join("long.wav");
        let samples: Vec<i16> = (0..16000 * secs)
            .map(|i| if i % 40 < 20 { 500 } else { -500 })
            .collect();
        crate::chunk::write_pcm_s16(&wav, 16000, &samples).unwrap();
        wav
    }

    /// Fake voxtype: prints "Piece <basename>." for the wav it is given.
    fn echo_piece() -> (&'static str, Vec<String>) {
        (
            "sh",
            vec![
                "-c".into(),
                "printf 'Loading audio file: x\\nPiece %s.' \"$(basename \"$1\" .wav)\"".into(),
                "fake-voxtype".into(),
            ],
        )
    }

    fn wait_result(job: &mut TranscribeJob) -> TranscribeResult {
        for _ in 0..600 {
            if let Some(result) = job.try_reap() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("transcribe did not finish");
    }

    #[test]
    fn short_wav_is_one_piece_and_writes_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let (prog, args) = echo_piece();
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, prog, &args).unwrap();
        let result = wait_result(&mut job);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.text, "Piece 00.");
        assert_eq!(
            std::fs::read_to_string(transcript_path(dir.path(), &note)).unwrap(),
            "Piece 00."
        );
    }

    #[test]
    fn long_wav_joins_pieces_in_order_with_single_spaces() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = long_wav(dir.path(), 130);
        let (prog, args) = echo_piece();
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, prog, &args).unwrap();
        let result = wait_result(&mut job);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.text, "Piece 00. Piece 01.");
        assert!(
            !crate::chunk::chunk_dir(dir.path(), &note).exists(),
            "pieces are removed after success"
        );
    }

    #[test]
    fn job_drops_thank_you_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = long_wav(dir.path(), 130);
        let args = vec![
            "-c".into(),
            "case \"$(basename \"$1\")\" in 00.wav) printf 'Thank you.';; *) printf 'Real words.';; esac".into(),
            "fake-voxtype".into(),
        ];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        let result = wait_result(&mut job);
        assert!(result.ok);
        assert_eq!(result.text, "Real words.");
    }

    #[test]
    fn all_thank_you_is_ok_and_empty_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let args = vec![
            "-c".into(),
            "printf 'Thank you.\\n'".into(),
            "fake-voxtype".into(),
        ];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        let result = wait_result(&mut job);
        assert!(result.ok);
        assert!(result.text.is_empty());
        assert!(!transcript_path(dir.path(), &note).exists());
    }

    #[test]
    fn repeated_sentences_are_collapsed_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let args = vec![
            "-c".into(),
            "printf 'I see. I see. I see. I see.'".into(),
            "fake-voxtype".into(),
        ];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        let result = wait_result(&mut job);
        assert_eq!(result.text, "I see. I see.");
    }

    #[test]
    fn a_running_job_is_in_flight_and_a_finished_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let args = vec!["-c".into(), "sleep 0.3; printf 'ok.'".into(), "x".into()];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        assert!(transcribe_in_flight(dir.path(), &note));
        wait_result(&mut job);
        assert!(!transcribe_in_flight(dir.path(), &note));
    }

    #[test]
    fn a_dead_pid_is_not_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let pid = job_pid_path(dir.path(), &note);
        std::fs::create_dir_all(pid.parent().unwrap()).unwrap();
        std::fs::write(&pid, "999999999").unwrap();
        assert!(!transcribe_in_flight(dir.path(), &note));
    }

    #[test]
    fn a_claim_for_a_same_named_note_elsewhere_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let other = dir.path().join("work/n.md");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        claim_transcribe(dir.path(), &other).unwrap();
        assert!(transcribe_in_flight(dir.path(), &other));
        assert!(!transcribe_in_flight(dir.path(), &note));
    }

    #[test]
    fn orphan_marker_becomes_the_retry_line_and_a_live_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::vault::Vault::open(dir.path()).unwrap();
        let orphan = dir.path().join("o.md");
        let live = dir.path().join("l.md");
        let done = dir.path().join("d.md");
        let raw = crate::raw::raw_note_body("Ramble", "2026-09-26 14:30 · 0:05");
        std::fs::write(&orphan, &raw).unwrap();
        std::fs::write(&live, &raw).unwrap();
        std::fs::write(&done, "# Done\n\nI said Transcribing… once.\n").unwrap();
        claim_transcribe(dir.path(), &live).unwrap();

        let recovered = recover_orphan_markers(&vault).unwrap();

        assert_eq!(recovered, vec![orphan.clone()]);
        let body = std::fs::read_to_string(&orphan).unwrap();
        assert!(!body.contains(crate::raw::TRANSCRIBING_MARKER), "{body}");
        assert!(crate::raw::has_failed_transcript(&body), "{body}");
        assert!(body.contains("recording is missing"), "{body}");
        assert!(!body.contains("to retry"), "nothing to retry from: {body}");
        assert_eq!(std::fs::read_to_string(&live).unwrap(), raw);
    }

    #[test]
    fn failing_piece_fails_the_job_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = long_wav(dir.path(), 130);
        let args = vec![
            "-c".into(),
            "case \"$(basename \"$1\")\" in 01.wav) echo 'boom' >&2; exit 3;; *) printf 'ok.';; esac".into(),
            "fake-voxtype".into(),
        ];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        let result = wait_result(&mut job);
        assert!(!result.ok);
        assert!(!result.cancelled);
        assert_eq!(result.message, "boom");
        assert_eq!(result.text, "ok.", "pieces before the failure are kept");
        assert!(!transcript_path(dir.path(), &note).exists());
        // The recording itself stays for the retry; its split copy does not.
        assert!(
            !crate::chunk::chunk_dir(dir.path(), &note).exists(),
            "pieces removed after a failure"
        );
        assert!(wav.exists());
    }

    #[test]
    fn cancel_mid_run_kills_current_piece_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = long_wav(dir.path(), 130);
        let args = vec!["-c".into(), "sleep 30".into(), "fake-voxtype".into()];
        let mut job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(job.is_running());
        job.cancel().unwrap();
        assert!(job.cancel_requested());
        let result = wait_result(&mut job);
        assert!(!result.ok);
        assert!(result.cancelled);
        assert!(!job.is_running());
        assert!(!transcript_path(dir.path(), &note).exists());
        assert!(!crate::chunk::chunk_dir(dir.path(), &note).exists());
    }

    #[test]
    fn missing_program_reports_error_result() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let mut job =
            TranscribeJob::start_with(dir.path(), &note, &wav, "notataka-voxtype-missing-xyz", &[])
                .unwrap();
        let result = wait_result(&mut job);
        assert!(!result.ok);
        assert!(result.message.contains("notataka-voxtype-missing-xyz"));
    }

    #[test]
    fn missing_wav_reports_error_result() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let (prog, args) = echo_piece();
        let mut job =
            TranscribeJob::start_with(dir.path(), &note, &dir.path().join("nope.wav"), prog, &args)
                .unwrap();
        let result = wait_result(&mut job);
        assert!(!result.ok);
    }

    #[test]
    fn dropping_a_running_job_kills_it() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let wav = short_wav(dir.path());
        let args = vec!["-c".into(), "sleep 30".into(), "fake-voxtype".into()];
        let job = TranscribeJob::start_with(dir.path(), &note, &wav, "sh", &args).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let flag = job.cancel_flag();
        drop(job);
        std::thread::sleep(Duration::from_millis(200));
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn transcript_header_has_time_and_length() {
        assert_eq!(
            transcript_header("2026-09-25 14:30", Duration::from_secs(390)),
            "2026-09-25 14:30 · 6:30"
        );
    }

    #[test]
    fn set_transcript_replaces_existing_section_body() {
        let body = "Typed.\n\n## Transcript\n\n2026-01-01 10:00\n\nold words\n";
        let out = set_transcript(body, "2026-01-02 11:00 · 0:03", "new words");
        assert_eq!(
            out,
            "Typed.\n\n## Transcript\n\n2026-01-02 11:00 · 0:03\n\nnew words"
        );
    }

    #[test]
    fn set_transcript_appends_when_missing() {
        let out = set_transcript("Typed.", "2026-01-02 11:00 · 0:03", "words");
        assert_eq!(
            out,
            "Typed.\n\n## Transcript\n\n2026-01-02 11:00 · 0:03\n\nwords"
        );
    }

    #[test]
    fn set_transcript_keeps_structured_blocks_above() {
        let body = "## Summary\n\ns\n\n## Ideas\n\ni\n\n## Actions\n\n- [ ] a\n\n## Transcript\n\nx\n\nold";
        let out = set_transcript(body, "h", "new");
        assert!(out.starts_with(
            "## Summary\n\ns\n\n## Ideas\n\ni\n\n## Actions\n\n- [ ] a\n\n## Transcript\n\nh\n\nnew"
        ));
    }

    #[test]
    fn land_transcript_keeps_text_typed_below_the_marker() {
        let marker = crate::raw::TRANSCRIBING_MARKER;
        let body = format!(
            "# Ramble\n\n## Transcript\n\n2026-01-02 11:00 · 6:30\n\n{marker}\n\n## Notes\n\ntyped while waiting\n"
        );
        let out = land_transcript(&body, "2026-01-02 11:00 · 6:30", "spoken words");
        assert!(out.contains("spoken words"), "{out}");
        assert!(out.contains("## Notes\n\ntyped while waiting"), "{out}");
        assert!(!out.contains(marker), "{out}");
    }

    #[test]
    fn land_transcript_without_marker_replaces_the_last_take() {
        let body = "## Transcript\n\n2026-01-02 11:00 · 0:07\n\nold take";
        let out = land_transcript(body, "2026-01-02 11:00 · 0:07", "new take");
        assert_eq!(
            out,
            set_transcript(body, "2026-01-02 11:00 · 0:07", "new take")
        );
    }

    #[test]
    fn set_transcript_replaces_only_the_last_take() {
        let body = "## Transcript\n\n2026-01-01 10:00 · 0:05\n\nfirst take\n\n2026-01-02 11:00 · 0:07\n\nsecond take\n";
        let out = set_transcript(body, "2026-01-03 12:00 · 0:07", "second redone");
        assert_eq!(
            out,
            "## Transcript\n\n2026-01-01 10:00 · 0:05\n\nfirst take\n\n2026-01-03 12:00 · 0:07\n\nsecond redone"
        );
    }

    #[test]
    fn transcribe_note_blocking_with_empty_text_leaves_note_alone() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let body = "## Transcript\n\n2026-01-01 10:00\n\nold words";
        std::fs::write(&note, body).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        let samples: Vec<i16> = vec![0; 16000];
        crate::chunk::write_pcm_s16(&wav, 16000, &samples).unwrap();
        let args = vec![
            "-c".into(),
            "printf 'Thank you.'".into(),
            "fake-voxtype".into(),
        ];
        let err = transcribe_note_blocking_with(dir.path(), &note, "sh", &args).unwrap_err();
        assert!(err.to_string().contains("empty"), "{err}");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), body);
    }

    #[test]
    fn transcribe_note_blocking_keeps_a_note_it_cannot_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let body = "# Typed\n\nprecious notes\n";
        std::fs::write(&note, body).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        crate::chunk::write_pcm_s16(&wav, 16000, &vec![0; 16000]).unwrap();
        let args = vec!["-c".into(), "printf 'real words here'".into(), "v".into()];
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = transcribe_note_blocking_with(dir.path(), &note, "sh", &args);
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(result.is_err(), "an unreadable note must not be rewritten");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), body);
    }

    #[test]
    fn transcribe_note_blocking_retry_keeps_the_original_start_time() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        let body = "# Ramble\n\n## Transcript\n\n2026-01-01 09:00 · 0:01\n\nTranscription failed; run notataka transcribe\n";
        std::fs::write(&note, body).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        crate::chunk::write_pcm_s16(&wav, 16000, &vec![0; 16000]).unwrap();
        let args = vec!["-c".into(), "printf 'real words here'".into(), "v".into()];
        transcribe_note_blocking_with(dir.path(), &note, "sh", &args).unwrap();
        let out = std::fs::read_to_string(&note).unwrap();
        assert!(
            out.contains("2026-01-01 09:00 · 0:01"),
            "start time must survive a retry: {out}"
        );
        assert!(out.contains("real words here"), "{out}");
        assert!(!out.contains("Transcription failed"), "{out}");
    }

    #[test]
    fn transcribe_note_blocking_without_wav_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-01-01-000000-abcd.md");
        std::fs::write(&note, "hi").unwrap();
        let err = transcribe_note_blocking(dir.path(), &note).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn only_a_whole_heading_line_opens_the_transcript() {
        assert!(has_transcript_heading("typed\n\n## Transcript  \n\nwords"));
        assert!(!has_transcript_heading("See ## Transcription later."));
        assert!(!has_transcript_heading("## Transcription\n"));
    }

    #[test]
    fn pw_record_on_path_finds_executable() {
        let dir = tempfile::tempdir().unwrap();
        make_executable(dir.path(), "pw-record");
        assert!(pw_record_on_path(dir.path()));
        assert!(!pw_record_on_path(""));
    }

    #[test]
    fn record_available_on_path_requires_both_tools() {
        let dir = tempfile::tempdir().unwrap();
        make_executable(dir.path(), "voxtype");
        assert!(voxtype_on_path(dir.path()));
        assert!(!record_available_on_path(dir.path()));
        make_executable(dir.path(), "pw-record");
        assert!(record_available_on_path(dir.path()));
    }

    #[test]
    fn transcribe_refuses_a_processed_note() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("s.md");
        let body = "# T\n\nok\n\n[Transcript](.transcripts/s.txt)\n";
        std::fs::write(&note, body).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        std::fs::write(&wav, b"RIFF").unwrap();
        let err = transcribe_note_blocking_with(dir.path(), &note, "true", &[]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains(".transcripts/s.txt"));
        assert_eq!(std::fs::read_to_string(&note).unwrap(), body);
    }

    #[test]
    fn transcribe_refuses_a_processed_note_with_text_below_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("s.md");
        let body = "# T\n\nok\n\n[Transcript](.transcripts/s.txt)\none more thought\n";
        std::fs::write(&note, body).unwrap();
        let wav = crate::recorder::audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        std::fs::write(&wav, b"RIFF").unwrap();
        let err = transcribe_note_blocking_with(dir.path(), &note, "true", &[]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), body);
    }

    /// One answer to "which line is the heading" and "is this a take
    /// header", for every reader of the section.
    #[test]
    fn the_first_transcript_heading_is_the_section() {
        let body = "# T\n\n## Transcript  \n\n2026-09-25 14:30 \u{b7} 6:30\n\nwords\n\n## Transcript\n\npasted\n";
        let (start, end) = transcript_heading(body).unwrap();
        assert_eq!(&body[start..end], "## Transcript  \n");
        assert_eq!(start, body.find("## Transcript").unwrap());
        // The fold, the split and the writer all use that same heading.
        assert_eq!(transcript_fold(body).unwrap().heading, start);
        let (above, _) = crate::process::split_at_transcript(body).unwrap();
        assert_eq!(above, "# T\n\n");
        let out = set_transcript(body, "2026-09-26 09:00 \u{b7} 1:00", "new take");
        assert!(out.find("new take").unwrap() < out.rfind("## Transcript").unwrap());
        assert!(!has_transcript_heading("### Transcript\n## Transcripts\n"));
    }

    #[test]
    fn a_take_header_is_a_stamp_with_an_optional_length() {
        assert_eq!(take_header_detail("2026-09-25 14:30"), Some(""));
        assert_eq!(
            take_header_detail("2026-09-25 14:30 \u{b7} 6:30"),
            Some("6:30")
        );
        assert_eq!(
            take_header_detail("  2026-09-25 14:30 \u{b7} 1:06:30  "),
            Some("1:06:30")
        );
        assert_eq!(
            take_header_detail("2026-09-25 14:30 \u{b7} from memo.txt"),
            Some("from memo.txt")
        );
        // Spoken lines that start with a date are words, not headers.
        for spoken in [
            "2026-09-25 was the day we met",
            "2026-09-25 14:30 is when it starts",
            "2026-09-25 14:30 \u{b7} then we left",
            "2026-09-25",
            "",
        ] {
            assert!(!is_take_header(spoken), "{spoken:?}");
        }
    }
}
