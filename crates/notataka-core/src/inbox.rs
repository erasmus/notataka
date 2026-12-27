//! Inbox: text or audio files dropped into `<vault>/Inbox/` become raw notes.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};

use crate::config::InboxConfig;

pub const SETTLE: Duration = Duration::from_secs(2);
pub const FFMPEG_MISSING: &str = "Inbox: install ffmpeg to import audio";

const TEXT: &[&str] = &["txt", "md", "markdown"];
const AUDIO: &[&str] = &["m4a", "mp3", "ogg", "opus", "wav", "aac", "flac", "webm"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxKind {
    Text,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxCandidate {
    pub path: PathBuf,
    pub kind: InboxKind,
    pub size: u64,
}

pub fn inbox_dir(vault_root: &Path, config: &InboxConfig) -> PathBuf {
    vault_root.join(&config.dir)
}

pub fn inbox_done_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".inbox-done")
}

pub fn inbox_kind(path: &Path) -> Option<InboxKind> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.') || crate::vault::is_note_filename(name) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if TEXT.contains(&ext.as_str()) {
        Some(InboxKind::Text)
    } else if AUDIO.contains(&ext.as_str()) {
        Some(InboxKind::Audio)
    } else {
        None
    }
}

/// Files in `dir` Notataka would adopt. A candidate has the same size as in
/// `previous` and was last written at least `SETTLE` before `now`, so a file
/// a sync client is still writing waits. Returns the sizes seen this time.
pub fn scan_inbox(
    dir: &Path,
    previous: &HashMap<PathBuf, u64>,
    now: SystemTime,
) -> (Vec<InboxCandidate>, HashMap<PathBuf, u64>) {
    let mut found = Vec::new();
    let mut sizes = HashMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return (found, sizes);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(kind) = inbox_kind(&path) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let size = meta.len();
        sizes.insert(path.clone(), size);
        // A clock ahead of ours (a phone's, kept by the sync tool) must not
        // hold a file forever: a future mtime counts as settled.
        let settled = meta.modified().is_ok_and(|m| match now.duration_since(m) {
            Ok(age) => age >= SETTLE,
            Err(_) => true,
        });
        if previous.get(&path) == Some(&size) && settled {
            found.push(InboxCandidate { path, kind, size });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    (found, sizes)
}

/// The note body for dropped text; empty when the text is blank.
pub fn text_note_body(title: &str, header: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    if crate::transcribe::has_transcript_heading(text) {
        let has_h1 = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| l.starts_with("# "));
        return if has_h1 {
            format!("{text}\n")
        } else {
            format!("# {title}\n\n{text}\n")
        };
    }
    format!(
        "# {title}\n\n{}\n",
        crate::transcribe::format_transcript_section(header, text)
    )
}

pub fn inbox_header(when: DateTime<Local>, duration: Option<Duration>, source: &str) -> String {
    let time = crate::transcribe::format_transcript_timestamp(when);
    match duration {
        Some(d) => format!(
            "{time} · {} · from {source}",
            crate::recorder::format_elapsed(d)
        ),
        None => format!("{time} · from {source}"),
    }
}

/// The longest imported recording that is converted, in seconds: four hours
/// is about 460 MB of 16 kHz mono WAV. The rest of a longer file is dropped.
pub const MAX_IMPORT_AUDIO_SECS: u32 = 4 * 60 * 60;

/// The largest text file that is imported; a bigger one is left in the Inbox.
pub const MAX_IMPORT_TEXT_BYTES: u64 = 5 * 1024 * 1024;

/// A dropped file is untrusted: ffmpeg may only read local files, so a
/// playlist-style container named `memo.mp3` cannot pull in other inputs;
/// only the first audio stream is taken, and the output length is capped.
pub fn ffmpeg_args(input: &Path, wav: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "-nostdin",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file",
        "-i",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(input.display().to_string());
    args.extend(
        [
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "pcm_s16le",
            "-t",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    args.push(MAX_IMPORT_AUDIO_SECS.to_string());
    args.push("-y".to_string());
    args.push(wav.display().to_string());
    args
}

/// Removes files in `.inbox-done/` older than `older_than`.
pub fn prune_inbox_done(
    vault_root: &Path,
    older_than: Duration,
    now: SystemTime,
) -> io::Result<usize> {
    let entries = match fs::read_dir(inbox_done_dir(vault_root)) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > older_than);
        if meta.is_file() && old {
            fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn imported_message(name: &str) -> String {
    format!("Imported \u{201c}{name}\u{201d} to Inbox")
}

pub fn importing_audio_message(name: &str) -> String {
    format!("Importing \u{201c}{name}\u{201d}… transcribing")
}

pub fn import_failed_message(name: &str, reason: &str) -> String {
    format!("Could not import \u{201c}{name}\u{201d}: {reason}")
}

pub fn lossy_message(name: &str) -> String {
    format!("\u{201c}{name}\u{201d} was not UTF-8; some characters were replaced")
}

use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};

use crate::vault::Vault;

/// Held while one process adopts; `flock` on `<vault>/.inbox.lock`.
pub struct InboxLock(#[allow(dead_code)] fs::File);

impl InboxLock {
    /// `Ok(None)` when another process holds the lock.
    pub fn try_acquire(vault_root: &Path) -> io::Result<Option<Self>> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(vault_root.join(".inbox.lock"))?;
        // A child process forked by another thread holds our previous lock
        // descriptor until its exec closes it, so a back-to-back re-lock can
        // see EWOULDBLOCK for a few microseconds. Retry briefly before giving
        // up; a lock that is really held stays held for far longer than this.
        for attempt in 0..10 {
            // SAFETY: flock on a descriptor we own; released when `file` drops.
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(Some(Self(file)));
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EWOULDBLOCK) {
                return Err(err);
            }
            if attempt < 9 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(None)
    }
}

#[derive(Clone, Debug)]
pub struct Ffmpeg {
    pub program: String,
    pub prefix_args: Vec<String>,
    pub timeout: Duration,
}

impl Ffmpeg {
    pub fn system() -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        crate::transcribe::executable_on_path(&path, "ffmpeg").then(|| Self {
            program: "ffmpeg".into(),
            prefix_args: Vec::new(),
            timeout: Duration::from_secs(60),
        })
    }

    fn convert(&self, input: &Path, wav: &Path) -> io::Result<()> {
        let mut child = Command::new(&self.program)
            .args(&self.prefix_args)
            .args(ffmpeg_args(input, wav))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        // Drain stderr as it comes: a noisy failure must not fill the pipe
        // and stall ffmpeg into the timeout.
        let stderr = child.stderr.take();
        let drain = std::thread::spawn(move || {
            let mut err = String::new();
            if let Some(mut s) = stderr {
                let _ = io::Read::read_to_string(&mut s, &mut err);
            }
            err
        });
        let deadline = std::time::Instant::now() + self.timeout;
        loop {
            if let Some(status) = child.try_wait()? {
                if status.success() {
                    return Ok(());
                }
                let err = drain.join().unwrap_or_default();
                let reason = err.lines().last().unwrap_or("").trim();
                let reason = if reason.is_empty() {
                    format!("ffmpeg exited with {status}")
                } else {
                    reason.to_string()
                };
                return Err(io::Error::other(reason));
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(io::ErrorKind::TimedOut, "ffmpeg timed out"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adopted {
    pub note: PathBuf,
    pub kind: InboxKind,
    pub source_name: String,
    pub wav: Option<PathBuf>,
    pub header: String,
    pub lossy: bool,
}

#[derive(Debug, Default)]
pub struct InboxScan {
    pub adopted: Vec<Adopted>,
    /// (file name, reason)
    pub failed: Vec<(String, String)>,
    pub sizes: HashMap<PathBuf, u64>,
    /// Some file was seen but is not stable yet; scan again after `SETTLE`.
    pub pending: bool,
    pub ffmpeg_missing: bool,
    /// Another scanner held the lock; nothing was looked at.
    pub busy: bool,
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn modified_local(path: &Path) -> DateTime<Local> {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .map(DateTime::<Local>::from)
        .unwrap_or_else(|_| Local::now())
}

/// Moves `file` to `.inbox-done/<stem>-<name>` and restarts its age there.
fn set_aside(vault_root: &Path, stem: &str, file: &Path) -> io::Result<PathBuf> {
    let done = inbox_done_dir(vault_root);
    crate::vault::create_private_dir(&done)?;
    let dest = done.join(format!("{stem}-{}", file_name(file)));
    fs::rename(file, &dest)?;
    let _ = fs::File::options()
        .write(true)
        .open(&dest)
        .and_then(|f| f.set_modified(SystemTime::now()));
    Ok(dest)
}

pub fn adopt_text(vault: &Vault, folder: &str, file: &Path) -> io::Result<Option<Adopted>> {
    let name = file_name(file);
    let when = modified_local(file);
    // Never read an arbitrarily large drop into memory.
    let size = fs::metadata(file)?.len();
    if size > MAX_IMPORT_TEXT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "text files over {} MB are not imported",
                MAX_IMPORT_TEXT_BYTES / (1024 * 1024)
            ),
        ));
    }
    let bytes = fs::read(file)?;
    let text = String::from_utf8_lossy(&bytes);
    let lossy = matches!(text, std::borrow::Cow::Owned(_));
    let header = inbox_header(when, None, &name);
    let body = text_note_body(&crate::raw::ramble_placeholder_title(when), &header, &text);
    let note = vault.create_note_in(Some(folder))?;
    let stem = crate::recorder::note_stem(&note.path)
        .unwrap_or_default()
        .to_string();
    if body.is_empty() {
        let _ = fs::remove_file(&note.path);
        set_aside(vault.root(), &stem, file)?;
        return Ok(None);
    }
    // The original moves only once the note is safely on disk:
    // a failed import leaves the file where it was.
    let written = crate::vault::write_atomic(&note.path, &body)
        .and_then(|_| set_aside(vault.root(), &stem, file));
    if let Err(err) = written {
        let _ = fs::remove_file(&note.path);
        return Err(err);
    }
    Ok(Some(Adopted {
        note: note.path,
        kind: InboxKind::Text,
        source_name: name,
        wav: None,
        header,
        lossy,
    }))
}

pub fn adopt_audio(
    vault: &Vault,
    folder: &str,
    file: &Path,
    ffmpeg: &Ffmpeg,
) -> io::Result<Adopted> {
    let name = file_name(file);
    let when = modified_local(file);
    let note = vault.create_note_in(Some(folder))?;
    let stem = crate::recorder::note_stem(&note.path)
        .unwrap_or_default()
        .to_string();
    let wav = crate::recorder::audio_path(vault.root(), &note.path);
    // Convert from the original in place, write the note, and only then move
    // the original: any failure leaves the drop in the Inbox with no leftovers.
    let done = crate::vault::create_private_dir(&crate::recorder::audio_dir(vault.root()))
        .and_then(|_| ffmpeg.convert(file, &wav))
        .and_then(|_| {
            let duration = crate::chunk::wav_duration(&wav).unwrap_or_default();
            let header = inbox_header(when, Some(duration), &name);
            let body =
                crate::raw::raw_note_body(&crate::raw::ramble_placeholder_title(when), &header);
            // Queued behind other imports, the marker is still in flight.
            crate::transcribe::claim_transcribe(vault.root(), &note.path)?;
            crate::vault::write_atomic(&note.path, &body)?;
            set_aside(vault.root(), &stem, file)?;
            Ok(header)
        });
    let header = match done {
        Ok(header) => header,
        Err(err) => {
            let _ = fs::remove_file(&wav);
            let _ = fs::remove_file(&note.path);
            // The claim too, and its folder when nothing else is in it.
            let claim = crate::transcribe::job_pid_path(vault.root(), &note.path);
            let _ = fs::remove_file(&claim);
            if let Some(jobs) = claim.parent() {
                let _ = fs::remove_dir(jobs);
            }
            return Err(err);
        }
    };
    Ok(Adopted {
        note: note.path,
        kind: InboxKind::Audio,
        source_name: name,
        wav: Some(wav),
        header,
        lossy: false,
    })
}

/// `<vault>/.inbox-failed`: the drops that could not be imported, one
/// `size<TAB>mtime<TAB>name` line each. A file listed here is not tried
/// again until it changes; it stays in the Inbox for the user.
pub fn inbox_failed_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".inbox-failed")
}

/// What identifies one state of a dropped file: its name, size and mtime.
fn failure_key(file: &Path) -> Option<String> {
    let meta = fs::metadata(file).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{}\t{mtime}\t{}", meta.len(), file_name(file)))
}

fn load_failures(vault_root: &Path) -> std::collections::BTreeSet<String> {
    fs::read_to_string(inbox_failed_path(vault_root))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn save_failures(vault_root: &Path, failures: &std::collections::BTreeSet<String>) {
    let path = inbox_failed_path(vault_root);
    if failures.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    let text: String = failures.iter().map(|line| format!("{line}\n")).collect();
    if let Err(err) = crate::vault::write_atomic(&path, &text) {
        eprintln!("notataka: could not write {}: {err}", path.display());
    }
}

pub fn adopt_inbox(
    vault: &Vault,
    folder: &str,
    ffmpeg: Option<&Ffmpeg>,
    previous: &HashMap<PathBuf, u64>,
) -> io::Result<InboxScan> {
    let dir = vault.root().join(folder);
    fs::create_dir_all(&dir)?;
    let Some(_lock) = InboxLock::try_acquire(vault.root())? else {
        return Ok(InboxScan {
            sizes: previous.clone(),
            busy: true,
            ..Default::default()
        });
    };
    let (candidates, sizes) = scan_inbox(&dir, previous, SystemTime::now());
    let mut scan = InboxScan {
        pending: sizes.len() > candidates.len(),
        sizes,
        ..Default::default()
    };
    let known = load_failures(vault.root());
    // Only the failures whose file is still there, unchanged, are kept.
    let mut failures: std::collections::BTreeSet<String> = known
        .iter()
        .filter(|line| {
            line.splitn(3, '\t')
                .nth(2)
                .and_then(|name| failure_key(&dir.join(name)))
                .is_some_and(|now| now == **line)
        })
        .cloned()
        .collect();
    for c in candidates {
        let key = failure_key(&c.path);
        if key.as_ref().is_some_and(|key| failures.contains(key)) {
            // Failed before and has not changed since: said once, not again.
            scan.sizes.remove(&c.path);
            continue;
        }
        let result = match (c.kind, ffmpeg) {
            (InboxKind::Text, _) => adopt_text(vault, folder, &c.path),
            (InboxKind::Audio, Some(ff)) => adopt_audio(vault, folder, &c.path, ff).map(Some),
            (InboxKind::Audio, None) => {
                scan.ffmpeg_missing = true;
                continue;
            }
        };
        scan.sizes.remove(&c.path);
        match result {
            Ok(Some(a)) => scan.adopted.push(a),
            Ok(None) => {}
            Err(err) => {
                failures.extend(key);
                scan.failed.push((file_name(&c.path), err.to_string()));
            }
        }
    }
    if failures != known {
        save_failures(vault.root(), &failures);
    }
    Ok(scan)
}

fn unique_in(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|n| dir.join(format!("{stem}-{n}{ext}")))
        .find(|p| !p.exists())
        .expect("some free name")
}

/// `notataka import <file>`: adopt one file now, copying it into the Inbox first
/// unless it is already there. No stable-size wait: the user asked for it.
pub fn import_file(
    vault: &Vault,
    folder: &str,
    file: &Path,
    ffmpeg: Option<&Ffmpeg>,
) -> io::Result<Option<Adopted>> {
    let name = file_name(file);
    let Some(kind) = inbox_kind(file) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} is not a text or audio file Notataka imports"),
        ));
    };
    if kind == InboxKind::Audio && ffmpeg.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "install ffmpeg to import audio",
        ));
    }
    let dir = vault.root().join(folder);
    fs::create_dir_all(&dir)?;
    let Some(_lock) = InboxLock::try_acquire(vault.root())? else {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "another Notataka is importing; try again",
        ));
    };
    let inside = fs::canonicalize(file)?.parent() == Some(fs::canonicalize(&dir)?.as_path());
    let src = if inside {
        file.to_path_buf()
    } else {
        let dest = unique_in(&dir, &name);
        fs::copy(file, &dest)?;
        dest
    };
    let result = match (kind, ffmpeg) {
        (InboxKind::Text, _) => adopt_text(vault, folder, &src),
        (InboxKind::Audio, Some(ff)) => adopt_audio(vault, folder, &src, ff).map(Some),
        (InboxKind::Audio, None) => unreachable!("checked above"),
    };
    if result.is_err() && !inside {
        // The caller still has the file; a copy left behind would be retried.
        let _ = fs::remove_file(&src);
    }
    result
}

/// A plain file name for `notataka import --stdin`: no directories, no dot
/// prefix, `stdin` when nothing usable is left.
fn stdin_name(name: &str) -> String {
    let flat: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect();
    let flat = flat.trim().trim_start_matches(['.', '-']).trim();
    if flat.is_empty() {
        "stdin".to_string()
    } else {
        flat.to_string()
    }
}

/// `notataka import --stdin [name]`: write `text` into the Inbox as `<name>.txt`, then adopt it.
pub fn import_text(
    vault: &Vault,
    folder: &str,
    name: &str,
    text: &str,
) -> io::Result<Option<Adopted>> {
    let dir = vault.root().join(folder);
    fs::create_dir_all(&dir)?;
    let name = stdin_name(name);
    let name = if inbox_kind(Path::new(&name)) == Some(InboxKind::Text) {
        name
    } else {
        format!("{name}.txt")
    };
    let dest = unique_in(&dir, &name);
    fs::write(&dest, text)?;
    let result = import_file(vault, folder, &dest, None);
    if result.is_err() {
        let _ = fs::remove_file(&dest);
    }
    result
}

pub fn transcribe_adopted_blocking(vault_root: &Path, adopted: &Adopted) -> io::Result<String> {
    transcribe_adopted_blocking_with(
        vault_root,
        adopted,
        crate::transcribe::voxtype_program(),
        &crate::transcribe::voxtype_prefix_args(),
    )
}

/// Headless transcription of an adopted audio note. The words replace the
/// `Transcribing…` marker, so the `· from <name>` header survives; a failure
/// writes the usual failure line in its place.
pub fn transcribe_adopted_blocking_with(
    vault_root: &Path,
    adopted: &Adopted,
    program: &str,
    prefix_args: &[String],
) -> io::Result<String> {
    let Some(wav) = &adopted.wav else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an audio import",
        ));
    };
    let fail = |partial: &str, reason: &str| {
        if let Ok(body) = fs::read_to_string(&adopted.note) {
            let line = crate::raw::transcribe_failed_text(partial, reason, &adopted.note);
            let _ = crate::vault::write_atomic(
                &adopted.note,
                &body.replace(crate::raw::TRANSCRIBING_MARKER, &line),
            );
        }
    };
    let mut job = crate::transcribe::TranscribeJob::start_with(
        vault_root,
        &adopted.note,
        wav,
        program,
        prefix_args,
    )?;
    let result = loop {
        match job.try_reap() {
            Some(r) => break r,
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    if !result.ok {
        fail(&result.text, &result.message);
        return Err(io::Error::other(result.message));
    }
    let text = if result.text.is_empty() {
        "(nothing was said)".to_string()
    } else {
        result.text.clone()
    };
    let body = fs::read_to_string(&adopted.note)?;
    crate::vault::write_atomic(
        &adopted.note,
        &crate::transcribe::land_transcript(&body, &adopted.header, &text),
    )?;
    Ok(result.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime};

    fn aged(path: &Path, secs: u64) {
        let when = SystemTime::now() - Duration::from_secs(secs);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    #[test]
    fn kind_by_extension() {
        for ext in ["txt", "md", "markdown", "TXT"] {
            assert_eq!(
                inbox_kind(Path::new(&format!("a.{ext}"))),
                Some(InboxKind::Text),
                "{ext}"
            );
        }
        for ext in [
            "m4a", "mp3", "ogg", "opus", "wav", "aac", "flac", "webm", "M4A",
        ] {
            assert_eq!(
                inbox_kind(Path::new(&format!("a.{ext}"))),
                Some(InboxKind::Audio),
                "{ext}"
            );
        }
        assert_eq!(inbox_kind(Path::new("notes.pdf")), None);
        assert_eq!(inbox_kind(Path::new(".hidden.txt")), None);
        assert_eq!(inbox_kind(Path::new("noext")), None);
    }

    #[test]
    fn dirs() {
        let cfg = InboxConfig::default();
        assert_eq!(inbox_dir(Path::new("/v"), &cfg), PathBuf::from("/v/Inbox"));
        assert_eq!(
            inbox_done_dir(Path::new("/v")),
            PathBuf::from("/v/.inbox-done")
        );
    }

    #[test]
    fn scan_needs_the_same_size_twice() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("memo.txt");
        fs::write(&f, "hello").unwrap();
        aged(&f, 10);
        let now = SystemTime::now();
        let (first, sizes) = scan_inbox(dir.path(), &HashMap::new(), now);
        assert!(first.is_empty(), "a file seen once is not stable yet");
        assert_eq!(sizes.get(&f), Some(&5));
        let (second, _) = scan_inbox(dir.path(), &sizes, now);
        assert_eq!(
            second,
            vec![InboxCandidate {
                path: f.clone(),
                kind: InboxKind::Text,
                size: 5
            }]
        );
        fs::write(&f, "hello world").unwrap();
        aged(&f, 10);
        let (third, _) = scan_inbox(dir.path(), &sizes, now);
        assert!(third.is_empty(), "size changed since the last scan");
    }

    #[test]
    fn scan_skips_a_file_whose_mtime_is_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("memo.m4a");
        fs::write(&f, "abc").unwrap();
        let mut prev = HashMap::new();
        prev.insert(f.clone(), 3);
        let (found, _) = scan_inbox(dir.path(), &prev, SystemTime::now());
        assert!(found.is_empty(), "written under 2 s ago");
    }

    #[test]
    fn scan_ignores_hidden_unknown_and_subdirs() {
        let dir = tempfile::tempdir().unwrap();
        for name in [".partial.txt", "doc.pdf"] {
            fs::write(dir.path().join(name), "x").unwrap();
            aged(&dir.path().join(name), 10);
        }
        fs::create_dir(dir.path().join("sub.txt")).unwrap();
        let (_, sizes) = scan_inbox(dir.path(), &HashMap::new(), SystemTime::now());
        assert!(sizes.is_empty(), "{sizes:?}");
    }

    #[test]
    fn scan_of_a_missing_dir_is_empty() {
        let (found, sizes) = scan_inbox(
            Path::new("/nonexistent/notataka-inbox"),
            &HashMap::new(),
            SystemTime::now(),
        );
        assert!(found.is_empty() && sizes.is_empty());
    }

    #[test]
    fn text_body_plain() {
        let body = text_note_body(
            "Ramble 2026-09-27 08:15",
            "2026-09-27 08:15 · from m.txt",
            "  hi there \n",
        );
        assert_eq!(
            body,
            "# Ramble 2026-09-27 08:15\n\n## Transcript\n\n2026-09-27 08:15 · from m.txt\n\nhi there\n"
        );
    }

    #[test]
    fn text_body_normalises_crlf() {
        let body = text_note_body("T", "H", "one\r\ntwo\r\n");
        assert!(body.ends_with("\n\none\ntwo\n"), "{body:?}");
        assert!(!body.contains('\r'));
    }

    #[test]
    fn text_body_keeps_existing_structure() {
        let text = "# Mine\n\n## Transcript\n\nwords\n";
        assert_eq!(
            text_note_body("T", "H", text),
            "# Mine\n\n## Transcript\n\nwords\n"
        );
        let no_title = "## Transcript\n\nwords";
        assert_eq!(
            text_note_body("T", "H", no_title),
            "# T\n\n## Transcript\n\nwords\n"
        );
    }

    #[test]
    fn text_body_blank_is_empty() {
        assert_eq!(text_note_body("T", "H", " \r\n\t"), "");
    }

    #[test]
    fn header_with_and_without_duration() {
        let when = chrono::Local
            .with_ymd_and_hms(2026, 9, 27, 8, 15, 0)
            .unwrap();
        assert_eq!(
            inbox_header(when, None, "m.txt"),
            "2026-09-27 08:15 · from m.txt"
        );
        assert_eq!(
            inbox_header(when, Some(Duration::from_secs(65)), "m.m4a"),
            "2026-09-27 08:15 · 1:05 · from m.m4a"
        );
    }

    #[test]
    fn ffmpeg_args_convert_to_16k_mono_s16() {
        assert_eq!(
            ffmpeg_args(Path::new("/i/a.m4a"), Path::new("/o/a.wav")),
            [
                "-nostdin",
                "-loglevel",
                "error",
                "-protocol_whitelist",
                "file",
                "-i",
                "/i/a.m4a",
                "-map",
                "0:a:0",
                "-vn",
                "-sn",
                "-dn",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-c:a",
                "pcm_s16le",
                "-t",
                "14400",
                "-y",
                "/o/a.wav"
            ]
        );
    }

    #[test]
    fn prune_removes_only_old_entries() {
        let dir = tempfile::tempdir().unwrap();
        let done = inbox_done_dir(dir.path());
        fs::create_dir_all(&done).unwrap();
        fs::write(done.join("old.txt"), "x").unwrap();
        fs::write(done.join("new.txt"), "x").unwrap();
        aged(&done.join("old.txt"), 31 * 24 * 3600);
        let n = prune_inbox_done(dir.path(), crate::TRASH_RETENTION, SystemTime::now()).unwrap();
        assert_eq!(n, 1);
        assert!(!done.join("old.txt").exists() && done.join("new.txt").exists());
        assert_eq!(
            prune_inbox_done(
                Path::new("/nonexistent"),
                crate::TRASH_RETENTION,
                SystemTime::now()
            )
            .unwrap(),
            0
        );
    }

    #[test]
    fn messages() {
        assert_eq!(
            imported_message("m.txt"),
            "Imported \u{201c}m.txt\u{201d} to Inbox"
        );
        assert_eq!(
            importing_audio_message("m.m4a"),
            "Importing \u{201c}m.m4a\u{201d}… transcribing"
        );
        assert_eq!(
            import_failed_message("m.m4a", "boom"),
            "Could not import \u{201c}m.m4a\u{201d}: boom"
        );
        assert_eq!(
            lossy_message("m.txt"),
            "\u{201c}m.txt\u{201d} was not UTF-8; some characters were replaced"
        );
    }

    use crate::Vault;

    fn setup() -> (tempfile::TempDir, Vault, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let inbox = dir.path().join("Inbox");
        fs::create_dir_all(&inbox).unwrap();
        (dir, vault, inbox)
    }

    /// `sh -c` fake ffmpeg: copies a real 1 s WAV to its last argument.
    fn fake_ffmpeg(dir: &Path, timeout: Duration) -> Ffmpeg {
        let fixture = dir.join("fixture.wav");
        crate::chunk::write_pcm_s16(&fixture, 16000, &vec![0; 16000]).unwrap();
        let script = format!(
            "for a; do last=$a; done; cp '{}' \"$last\"",
            fixture.display()
        );
        Ffmpeg {
            program: "sh".into(),
            prefix_args: vec!["-c".into(), script, "ffmpeg".into()],
            timeout,
        }
    }

    fn failing_ffmpeg(script: &str, timeout: Duration) -> Ffmpeg {
        Ffmpeg {
            program: "sh".into(),
            prefix_args: vec!["-c".into(), script.into(), "ffmpeg".into()],
            timeout,
        }
    }

    #[test]
    fn adopt_text_moves_the_file_and_writes_the_note_in_the_inbox() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("memo.txt");
        fs::write(&src, "buy milk\r\n").unwrap();
        let a = adopt_text(&vault, "Inbox", &src).unwrap().unwrap();
        assert!(!src.exists(), "source moved out");
        assert_eq!(a.note.parent().unwrap(), inbox);
        assert_eq!(a.kind, InboxKind::Text);
        assert_eq!(a.source_name, "memo.txt");
        let body = fs::read_to_string(&a.note).unwrap();
        assert!(body.starts_with("# Ramble "), "{body}");
        assert!(body.contains(" · from memo.txt\n\nbuy milk\n"), "{body}");
        assert!(crate::is_raw_note(&body));
        let stem = crate::note_stem(&a.note).unwrap();
        assert!(inbox_done_dir(dir.path())
            .join(format!("{stem}-memo.txt"))
            .exists());
    }

    #[test]
    fn adopt_text_leaves_an_oversized_file_where_it_is() {
        let (_dir, vault, inbox) = setup();
        let src = inbox.join("huge.txt");
        let f = fs::File::create(&src).unwrap();
        f.set_len(MAX_IMPORT_TEXT_BYTES + 1).unwrap();
        let err = adopt_text(&vault, "Inbox", &src).unwrap_err();
        assert!(err.to_string().contains("5 MB"), "{err}");
        assert!(src.exists());
        assert_eq!(vault.list().unwrap().len(), 0);
    }

    #[test]
    fn adopt_text_blank_sets_the_file_aside_without_a_note() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("blank.txt");
        fs::write(&src, " \n").unwrap();
        assert_eq!(adopt_text(&vault, "Inbox", &src).unwrap(), None);
        assert!(!src.exists());
        assert_eq!(fs::read_dir(inbox_done_dir(dir.path())).unwrap().count(), 1);
        assert_eq!(vault.list().unwrap().len(), 0);
    }

    #[test]
    fn adopt_text_decodes_lossily_and_flags_it() {
        let (_dir, vault, inbox) = setup();
        let src = inbox.join("win.txt");
        fs::write(&src, b"caf\xe9\r\nok\r\n").unwrap();
        let a = adopt_text(&vault, "Inbox", &src).unwrap().unwrap();
        assert!(a.lossy);
        let body = fs::read_to_string(&a.note).unwrap();
        assert!(body.contains("caf\u{FFFD}\nok\n"), "{body:?}");
    }

    #[test]
    fn adopt_audio_converts_and_writes_a_raw_note_with_the_marker() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("memo.m4a");
        fs::write(&src, "not really audio").unwrap();
        let ff = fake_ffmpeg(dir.path(), Duration::from_secs(5));
        let a = adopt_audio(&vault, "Inbox", &src, &ff).unwrap();
        let wav = a.wav.clone().unwrap();
        assert_eq!(wav, crate::audio_path(dir.path(), &a.note));
        assert!(wav.exists());
        let body = fs::read_to_string(&a.note).unwrap();
        assert!(body.contains(crate::TRANSCRIBING_MARKER), "{body}");
        assert!(
            a.header.ends_with(" · 0:01 · from memo.m4a"),
            "{}",
            a.header
        );
        assert!(body.contains(&a.header));
        assert!(!src.exists());
    }

    #[test]
    fn adopt_audio_failure_moves_the_original_back() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("bad.m4a");
        fs::write(&src, "x").unwrap();
        let ff = failing_ffmpeg(
            "echo 'Invalid data found' >&2; exit 1",
            Duration::from_secs(5),
        );
        let err = adopt_audio(&vault, "Inbox", &src, &ff).unwrap_err();
        assert!(err.to_string().contains("Invalid data found"), "{err}");
        assert!(src.exists(), "original back in the Inbox");
        assert_eq!(vault.list().unwrap().len(), 0, "no note");
        assert!(
            !crate::audio_dir(dir.path()).exists()
                || fs::read_dir(crate::audio_dir(dir.path())).unwrap().count() == 0
        );
    }

    #[test]
    fn adopt_audio_timeout_moves_the_original_back() {
        let (_dir, vault, inbox) = setup();
        let src = inbox.join("slow.m4a");
        fs::write(&src, "x").unwrap();
        let ff = failing_ffmpeg("sleep 5", Duration::from_millis(200));
        let started = std::time::Instant::now();
        let err = adopt_audio(&vault, "Inbox", &src, &ff).unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "child was killed"
        );
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(src.exists());
    }

    #[test]
    fn adopt_inbox_adopts_every_stable_file_in_name_order() {
        let (dir, vault, inbox) = setup();
        for name in ["b.txt", "a.m4a", "c.txt"] {
            fs::write(inbox.join(name), "words").unwrap();
            aged(&inbox.join(name), 10);
        }
        let ff = fake_ffmpeg(dir.path(), Duration::from_secs(5));
        let first = adopt_inbox(&vault, "Inbox", Some(&ff), &HashMap::new()).unwrap();
        assert!(first.adopted.is_empty() && first.pending);
        let second = adopt_inbox(&vault, "Inbox", Some(&ff), &first.sizes).unwrap();
        let names: Vec<_> = second
            .adopted
            .iter()
            .map(|a| a.source_name.as_str())
            .collect();
        assert_eq!(names, ["a.m4a", "b.txt", "c.txt"]);
        assert!(!second.pending);
        assert_eq!(vault.list().unwrap().len(), 3);
    }

    /// A file that cannot be imported is reported once, then left
    /// alone until it changes.
    #[test]
    fn a_failed_import_is_not_retried_until_the_file_changes() {
        let (dir, vault, inbox) = setup();
        let big = inbox.join("huge.txt");
        fs::File::create(&big)
            .unwrap()
            .set_len(MAX_IMPORT_TEXT_BYTES + 1)
            .unwrap();
        aged(&big, 10);
        let first = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let second = adopt_inbox(&vault, "Inbox", None, &first.sizes).unwrap();
        assert_eq!(second.failed.len(), 1, "{:?}", second.failed);
        assert!(inbox_failed_path(dir.path()).exists());

        // Later scans, from this process or a fresh one, say nothing more.
        let third = adopt_inbox(&vault, "Inbox", None, &second.sizes).unwrap();
        let fourth = adopt_inbox(&vault, "Inbox", None, &third.sizes).unwrap();
        let fresh = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let fresh2 = adopt_inbox(&vault, "Inbox", None, &fresh.sizes).unwrap();
        for scan in [&third, &fourth, &fresh, &fresh2] {
            assert!(scan.failed.is_empty(), "{:?}", scan.failed);
            assert!(scan.adopted.is_empty());
        }
        assert!(big.exists(), "the drop stays in the Inbox");

        // The file changed: it gets its chance again, and the list is cleared.
        fs::write(&big, "now a small note").unwrap();
        aged(&big, 5);
        let a = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let b = adopt_inbox(&vault, "Inbox", None, &a.sizes).unwrap();
        assert_eq!(b.adopted.len(), 1, "{:?}", b.failed);
        assert!(!inbox_failed_path(dir.path()).exists());
    }

    #[test]
    fn adopt_inbox_without_ffmpeg_leaves_audio_and_adopts_text() {
        let (_dir, vault, inbox) = setup();
        for name in ["a.m4a", "b.txt"] {
            fs::write(inbox.join(name), "words").unwrap();
            aged(&inbox.join(name), 10);
        }
        let first = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let second = adopt_inbox(&vault, "Inbox", None, &first.sizes).unwrap();
        assert!(second.ffmpeg_missing);
        assert!(
            !second.pending,
            "stable audio waiting on ffmpeg is not 'pending'"
        );
        assert_eq!(second.adopted.len(), 1);
        assert!(inbox.join("a.m4a").exists());
    }

    #[test]
    fn adopt_inbox_reports_a_failure_and_continues() {
        let (_dir, vault, inbox) = setup();
        for name in ["a.m4a", "b.txt"] {
            fs::write(inbox.join(name), "words").unwrap();
            aged(&inbox.join(name), 10);
        }
        let ff = failing_ffmpeg("exit 1", Duration::from_secs(5));
        let first = adopt_inbox(&vault, "Inbox", Some(&ff), &HashMap::new()).unwrap();
        let second = adopt_inbox(&vault, "Inbox", Some(&ff), &first.sizes).unwrap();
        assert_eq!(second.failed.len(), 1);
        assert_eq!(second.failed[0].0, "a.m4a");
        assert_eq!(second.adopted.len(), 1);
    }

    #[test]
    fn adopted_notes_are_never_adopted_again() {
        let (_dir, vault, inbox) = setup();
        fs::write(inbox.join("m.txt"), "words").unwrap();
        aged(&inbox.join("m.txt"), 10);
        let first = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let second = adopt_inbox(&vault, "Inbox", None, &first.sizes).unwrap();
        assert_eq!(second.adopted.len(), 1);
        let note = second.adopted[0].note.clone();
        aged(&note, 10);
        let third = adopt_inbox(&vault, "Inbox", None, &second.sizes).unwrap();
        let fourth = adopt_inbox(&vault, "Inbox", None, &third.sizes).unwrap();
        assert!(third.adopted.is_empty() && fourth.adopted.is_empty());
        assert!(third.failed.is_empty() && fourth.failed.is_empty());
        assert!(!fourth.pending, "a note is not a pending drop");
        assert!(note.exists(), "the note stays where it is");
        assert_eq!(vault.list().unwrap().len(), 1);
    }

    #[test]
    fn a_failed_set_aside_leaves_the_original_and_no_note() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("memo.txt");
        fs::write(&src, "words").unwrap();
        // .inbox-done cannot be created: it is a file
        fs::write(inbox_done_dir(dir.path()), "in the way").unwrap();
        assert!(adopt_text(&vault, "Inbox", &src).is_err());
        assert!(src.exists(), "the original stays in the Inbox");
        assert_eq!(vault.list().unwrap().len(), 0, "no half note");
    }

    #[test]
    fn a_failed_audio_set_aside_leaves_the_original_and_no_wav() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("m.m4a");
        fs::write(&src, "x").unwrap();
        fs::write(inbox_done_dir(dir.path()), "in the way").unwrap();
        let ff = fake_ffmpeg(dir.path(), Duration::from_secs(5));
        assert!(adopt_audio(&vault, "Inbox", &src, &ff).is_err());
        assert!(src.exists());
        assert_eq!(vault.list().unwrap().len(), 0);
        assert_eq!(
            fs::read_dir(crate::recorder::audio_dir(dir.path()))
                .map(|d| d.count())
                .unwrap_or(0),
            0,
            "no orphan WAV"
        );
    }

    #[test]
    fn a_future_mtime_counts_as_settled() {
        let (_dir, vault, inbox) = setup();
        let p = inbox.join("m.txt");
        fs::write(&p, "words").unwrap();
        File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
        let first = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        let second = adopt_inbox(&vault, "Inbox", None, &first.sizes).unwrap();
        assert_eq!(second.adopted.len(), 1);
        assert!(!second.pending);
    }

    #[test]
    fn adopt_inbox_reports_a_busy_lock() {
        let (dir, vault, _inbox) = setup();
        let held = InboxLock::try_acquire(dir.path()).unwrap().unwrap();
        let scan = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        assert!(scan.busy);
        drop(held);
        let scan = adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        assert!(!scan.busy);
    }

    #[test]
    fn adopt_inbox_recreates_a_deleted_inbox() {
        let (_dir, vault, inbox) = setup();
        fs::remove_dir(&inbox).unwrap();
        adopt_inbox(&vault, "Inbox", None, &HashMap::new()).unwrap();
        assert!(inbox.is_dir());
    }

    #[test]
    fn second_scan_while_locked_adopts_nothing() {
        let (dir, vault, inbox) = setup();
        fs::write(inbox.join("a.txt"), "words").unwrap();
        aged(&inbox.join("a.txt"), 10);
        let mut prev = HashMap::new();
        prev.insert(inbox.join("a.txt"), 5);
        let held = InboxLock::try_acquire(dir.path())
            .unwrap()
            .expect("first lock");
        let scan = adopt_inbox(&vault, "Inbox", None, &prev).unwrap();
        assert!(scan.adopted.is_empty());
        assert_eq!(scan.sizes, prev, "previous sizes carried over");
        drop(held);
        assert_eq!(
            adopt_inbox(&vault, "Inbox", None, &prev)
                .unwrap()
                .adopted
                .len(),
            1
        );
    }

    #[test]
    fn import_copies_a_file_from_outside() {
        let (dir, vault, inbox) = setup();
        let outside = dir.path().join("elsewhere.txt");
        fs::write(&outside, "from outside").unwrap();
        let a = import_file(&vault, "Inbox", &outside, None)
            .unwrap()
            .unwrap();
        assert!(outside.exists(), "import copies, the original stays");
        assert_eq!(a.note.parent().unwrap(), inbox);
    }

    #[test]
    fn import_of_a_file_in_the_inbox_adopts_in_place() {
        let (dir, vault, inbox) = setup();
        let src = inbox.join("here.txt");
        fs::write(&src, "in place").unwrap();
        import_file(&vault, "Inbox", &src, None).unwrap().unwrap();
        assert!(!src.exists());
        assert_eq!(
            fs::read_dir(inbox_done_dir(dir.path())).unwrap().count(),
            1,
            "not copied first"
        );
    }

    #[test]
    fn import_rejects_unknown_and_audio_without_ffmpeg() {
        let (dir, vault, _inbox) = setup();
        let pdf = dir.path().join("x.pdf");
        fs::write(&pdf, "x").unwrap();
        let err = import_file(&vault, "Inbox", &pdf, None).unwrap_err();
        assert!(
            err.to_string().contains("is not a text or audio file"),
            "{err}"
        );
        let m4a = dir.path().join("x.m4a");
        fs::write(&m4a, "x").unwrap();
        let err = import_file(&vault, "Inbox", &m4a, None).unwrap_err();
        assert_eq!(err.to_string(), "install ffmpeg to import audio");
    }

    #[test]
    fn import_text_names_the_file_and_avoids_collisions() {
        let (_dir, vault, inbox) = setup();
        fs::write(inbox.join("stdin.txt"), "someone else's").unwrap();
        let a = import_text(&vault, "Inbox", "stdin", "piped words")
            .unwrap()
            .unwrap();
        assert_eq!(a.source_name, "stdin-1.txt");
        assert!(
            inbox.join("stdin.txt").exists(),
            "the other file is untouched"
        );
    }

    #[test]
    fn import_text_sanitises_the_name() {
        let (_dir, vault, inbox) = setup();
        let a = import_text(&vault, "Inbox", "Meeting 9/29", "words")
            .unwrap()
            .unwrap();
        assert_eq!(a.source_name, "Meeting 9-29.txt");
        let a = import_text(&vault, "Inbox", ".secret", "words")
            .unwrap()
            .unwrap();
        assert_eq!(a.source_name, "secret.txt");
        let a = import_text(&vault, "Inbox", "../../x", "words")
            .unwrap()
            .unwrap();
        assert_eq!(a.source_name, "x.txt");
        let a = import_text(&vault, "Inbox", "  ", "words")
            .unwrap()
            .unwrap();
        assert_eq!(a.source_name, "stdin.txt");
        let stray: Vec<_> = fs::read_dir(&inbox)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".md"))
            .collect();
        assert!(stray.is_empty(), "{stray:?}");
    }

    #[test]
    fn import_text_removes_its_file_when_adoption_fails() {
        let (dir, vault, inbox) = setup();
        let held = InboxLock::try_acquire(dir.path()).unwrap().unwrap();
        let err = import_text(&vault, "Inbox", "memo", "words").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        drop(held);
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0, "no stray copy");
    }

    #[test]
    fn import_file_removes_its_copy_when_adoption_fails() {
        let (dir, vault, inbox) = setup();
        let outside = dir.path().join("phone.m4a");
        fs::write(&outside, "x").unwrap();
        let ff = failing_ffmpeg("exit 1", Duration::from_secs(5));
        assert!(import_file(&vault, "Inbox", &outside, Some(&ff)).is_err());
        assert!(outside.exists(), "the caller's file is untouched");
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0, "no stray copy");
    }

    #[test]
    fn transcribe_adopted_lands_the_words_under_the_same_header() {
        let (dir, vault, inbox) = setup();
        fs::write(inbox.join("m.m4a"), "x").unwrap();
        let ff = fake_ffmpeg(dir.path(), Duration::from_secs(5));
        let a = adopt_audio(&vault, "Inbox", &inbox.join("m.m4a"), &ff).unwrap();
        let args = vec!["-c".into(), "printf 'real words here'".into(), "v".into()];
        let text = transcribe_adopted_blocking_with(dir.path(), &a, "sh", &args).unwrap();
        assert_eq!(text, "real words here");
        let body = fs::read_to_string(&a.note).unwrap();
        assert!(
            body.contains(&format!("{}\n\nreal words here", a.header)),
            "{body}"
        );
        assert!(!body.contains(crate::TRANSCRIBING_MARKER));
    }

    #[test]
    fn transcribe_adopted_failure_writes_the_failure_line() {
        let (dir, vault, inbox) = setup();
        fs::write(inbox.join("m.m4a"), "x").unwrap();
        let ff = fake_ffmpeg(dir.path(), Duration::from_secs(5));
        let a = adopt_audio(&vault, "Inbox", &inbox.join("m.m4a"), &ff).unwrap();
        let args = vec!["-c".into(), "exit 3".into(), "v".into()];
        assert!(transcribe_adopted_blocking_with(dir.path(), &a, "sh", &args).is_err());
        let body = fs::read_to_string(&a.note).unwrap();
        assert!(crate::has_failed_transcript(&body), "{body}");
    }
}
