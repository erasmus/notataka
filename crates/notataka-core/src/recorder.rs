use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub fn audio_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".audio")
}

pub fn note_stem(note_path: &Path) -> Option<&str> {
    note_path.file_stem()?.to_str()
}

pub fn audio_path(vault_root: &Path, note_path: &Path) -> PathBuf {
    let stem = note_stem(note_path).unwrap_or("note");
    audio_dir(vault_root).join(format!("{stem}.wav"))
}

pub fn pw_record_program() -> &'static str {
    "pw-record"
}

pub fn pw_record_args(wav_path: &Path) -> Vec<String> {
    vec![
        "--rate".to_string(),
        "16000".to_string(),
        "--channels".to_string(),
        "1".to_string(),
        "--format".to_string(),
        "s16".to_string(),
        "--container".to_string(),
        "wav".to_string(),
        wav_path.to_string_lossy().into_owned(),
    ]
}

/// Unit tests must never touch the real default source.
pub fn mic_program() -> &'static str {
    if cfg!(test) {
        "notataka-wpctl-disabled-in-tests"
    } else {
        "wpctl"
    }
}

const DEFAULT_SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";

/// `wpctl get-volume` prints e.g. `Volume: 0.40 [MUTED]`. Any failure (no
/// wpctl, no PipeWire) reads as "not muted" so recording proceeds untouched.
fn source_is_muted(program: &str) -> bool {
    Command::new(program)
        .args(["get-volume", DEFAULT_SOURCE])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("[MUTED]")
        })
}

fn set_source_muted(program: &str, muted: bool) {
    let _ = Command::new(program)
        .args(["set-mute", DEFAULT_SOURCE, if muted { "1" } else { "0" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Shown when the microphone is muted and `[ramble] unmute_mic = false`.
pub const MIC_MUTED_MESSAGE: &str =
    "the microphone is muted; unmute it, or set unmute_mic = true under [ramble]";

/// `$XDG_STATE_HOME/notataka/mic-unmuted`: exists while a Notataka process has the
/// default source unmuted for a take, and holds that process's pid. Unit
/// tests get none unless they ask (`Recorder::with_mic_marker`).
pub fn mic_marker_path() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        Some(
            crate::paths::xdg_state_home()
                .join("notataka")
                .join("mic-unmuted"),
        )
    }
}

fn pid_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the pid exists.
    pid != 0 && unsafe { libc::kill(pid as i32, 0) } == 0
}

/// A Notataka that unmuted the microphone and then died (killed, crashed) never
/// muted it again. Its marker is still there: mute the source and
/// clear the marker. A marker of a process that is still alive is its own
/// take and is left alone. Returns true when the mic was muted again.
pub fn remute_after_crash(marker: &Path, program: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(marker) else {
        return false;
    };
    let pid = text.trim().parse::<u32>().unwrap_or(0);
    if pid != std::process::id() && pid_alive(pid) {
        return false;
    }
    set_source_muted(program, true);
    let _ = std::fs::remove_file(marker);
    true
}

/// `remute_after_crash` for the real marker and `wpctl`; call at startup.
pub fn remute_mic_after_crash() -> bool {
    mic_marker_path().is_some_and(|marker| remute_after_crash(&marker, mic_program()))
}

pub fn format_elapsed(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn silent_recording_message() -> &'static str {
    "Nothing recorded. Is mic muted?"
}

/// Stopped before pw-record wrote any audio.
pub fn empty_recording_message() -> &'static str {
    "Nothing recorded."
}

/// No WAV, or one too short to hold a header: there is nothing to transcribe
/// or retry.
fn wav_is_missing(path: &Path) -> bool {
    std::fs::metadata(path).map_or(true, |m| m.len() <= 44)
}

/// Peak of the last `tail_samples` of a growing s16 WAV, in `0.0..=1.0`.
/// Reads only the tail so a long ramble does not rescan the whole file.
pub fn wav_tail_level(path: &Path, tail_samples: usize) -> Option<f32> {
    if tail_samples == 0 {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    // Standard PCM header is 44 bytes. A file still being written keeps PCM at the end.
    if len <= 44 {
        return None;
    }
    let want = (tail_samples as u64).saturating_mul(2);
    let mut start = len.saturating_sub(want).max(44);
    if start % 2 == 1 {
        start += 1;
    }
    if start >= len {
        return Some(0.0);
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(len - start).read_to_end(&mut buf).ok()?;
    let mut max = 0i32;
    for sample in buf.as_chunks::<2>().0 {
        let s = i16::from_le_bytes([sample[0], sample[1]]) as i32;
        max = max.max(s.abs());
    }
    Some(max as f32 / 32767.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingTarget {
    pub wav_path: PathBuf,
    pub stem: String,
    pub note_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedRecording {
    pub target: RecordingTarget,
    pub ok: bool,
    pub message: String,
}

pub struct Recorder {
    child: Option<Child>,
    started: Option<Instant>,
    target: Option<RecordingTarget>,
    requested_stop: bool,
    mic_program: String,
    /// The default source was muted at start and we unmuted it; re-mute on stop.
    unmuted_mic: bool,
    /// pw-record's stderr goes to an unnamed temp file, not a pipe: a pipe
    /// that nobody reads during a long take fills up and stalls it.
    stderr_file: Option<std::fs::File>,
    /// `[ramble] unmute_mic`: false refuses to record a muted mic instead.
    unmute_mic: bool,
    /// Where "we unmuted it" is written down, so a crash can be undone later.
    mic_marker: Option<PathBuf>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    pub fn new() -> Self {
        Self::with_mic_program(mic_program())
    }

    pub fn with_mic_program(program: &str) -> Self {
        Self {
            child: None,
            started: None,
            target: None,
            requested_stop: false,
            mic_program: program.to_string(),
            unmuted_mic: false,
            stderr_file: None,
            unmute_mic: true,
            mic_marker: mic_marker_path(),
        }
    }

    /// `[ramble] unmute_mic`. Unmuting is system-wide: every app hears the
    /// microphone for the length of the take, a muted video call included.
    pub fn set_unmute_mic(&mut self, on: bool) {
        self.unmute_mic = on;
    }

    pub fn with_mic_marker(mut self, marker: PathBuf) -> Self {
        self.mic_marker = Some(marker);
        self
    }

    pub fn is_recording(&self) -> bool {
        self.child.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.started.map(|t| t.elapsed()).unwrap_or_default()
    }

    pub fn target(&self) -> Option<&RecordingTarget> {
        self.target.as_ref()
    }

    pub fn start(&mut self, vault_root: &Path, note_path: &Path) -> io::Result<RecordingTarget> {
        let wav = audio_path(vault_root, note_path);
        let args = pw_record_args(&wav);
        self.start_with(vault_root, note_path, pw_record_program(), &args)
    }

    pub fn start_with(
        &mut self,
        vault_root: &Path,
        note_path: &Path,
        program: &str,
        args: &[String],
    ) -> io::Result<RecordingTarget> {
        if self.child.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "already recording",
            ));
        }
        let stem = note_stem(note_path).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "note path has no file stem")
        })?;
        // An earlier Notataka may have died with the mic unmuted: put that right
        // first, so this take sees (and later restores) the user's own state.
        if let Some(marker) = &self.mic_marker {
            remute_after_crash(marker, &self.mic_program);
        }
        let muted = source_is_muted(&self.mic_program);
        if muted && !self.unmute_mic {
            return Err(io::Error::other(MIC_MUTED_MESSAGE));
        }
        let wav_path = audio_path(vault_root, note_path);
        crate::vault::create_private_dir(&audio_dir(vault_root))?;
        let stderr_file = tempfile::tempfile()?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_file.try_clone()?);
        self.stderr_file = Some(stderr_file);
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
        // Mics kept muted at rest (push-to-talk setups) would record silence.
        if muted {
            // The marker first: a crash between the two must still be undone.
            if let Some(marker) = &self.mic_marker {
                if let Some(dir) = marker.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(marker, std::process::id().to_string());
            }
            set_source_muted(&self.mic_program, false);
            self.unmuted_mic = true;
        }
        let child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                self.restore_mic();
                return Err(err);
            }
        };
        let target = RecordingTarget {
            wav_path,
            stem: stem.to_string(),
            note_path: note_path.to_path_buf(),
        };
        self.child = Some(child);
        self.started = Some(Instant::now());
        self.target = Some(target.clone());
        self.requested_stop = false;
        Ok(target)
    }

    pub fn interrupt(&mut self) -> io::Result<()> {
        let Some(child) = self.child.as_ref() else {
            return Ok(());
        };
        self.requested_stop = true;
        crate::signals::interrupt(child.id())
    }

    pub fn try_reap(&mut self) -> io::Result<Option<StoppedRecording>> {
        let status = {
            let Some(child) = self.child.as_mut() else {
                return Ok(None);
            };
            match child.try_wait()? {
                Some(status) => status,
                None => return Ok(None),
            }
        };
        let mut child = self.child.take().unwrap();
        Ok(Some(self.conclude(&mut child, status)))
    }

    pub fn stop(&mut self) -> io::Result<Option<StoppedRecording>> {
        if self.child.is_none() {
            return Ok(None);
        }
        if let Some(stopped) = self.try_reap()? {
            return Ok(Some(stopped));
        }
        self.interrupt()?;
        let mut child = self.child.take().unwrap();
        let status = match wait_status(&mut child, Duration::from_secs(2))? {
            Some(status) => status,
            None => {
                let _ = child.kill();
                child.wait()?
            }
        };
        Ok(Some(self.conclude(&mut child, status)))
    }

    pub fn force_kill(&mut self) -> io::Result<Option<StoppedRecording>> {
        let Some(mut child) = self.child.take() else {
            return Ok(None);
        };
        let _ = child.kill();
        let status = child.wait()?;
        Ok(Some(self.conclude(&mut child, status)))
    }

    fn conclude(
        &mut self,
        child: &mut Child,
        status: std::process::ExitStatus,
    ) -> StoppedRecording {
        let _ = child;
        let stderr = read_stderr(self.stderr_file.take());
        self.restore_mic();
        self.started = None;
        let target = self.target.take().expect("recording target");
        let mut ok = recording_finished_ok(status, self.requested_stop);
        self.requested_stop = false;
        let mut message = if ok {
            String::new()
        } else if stderr.is_empty() {
            format!("pw-record exited unsuccessfully ({status})")
        } else {
            stderr
        };
        if ok && wav_is_missing(&target.wav_path) {
            ok = false;
            message = empty_recording_message().to_string();
        } else if ok && crate::chunk::wav_is_silent(&target.wav_path).unwrap_or(false) {
            ok = false;
            message = silent_recording_message().to_string();
        }
        StoppedRecording {
            target,
            ok,
            message,
        }
    }

    fn restore_mic(&mut self) {
        if std::mem::take(&mut self.unmuted_mic) {
            set_source_muted(&self.mic_program, true);
            if let Some(marker) = &self.mic_marker {
                let _ = std::fs::remove_file(marker);
            }
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn wait_status(
    child: &mut Child,
    timeout: Duration,
) -> io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The end of what the recorder wrote to stderr (at most 4 kB of it).
fn read_stderr(file: Option<std::fs::File>) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const TAIL: u64 = 4096;
    let Some(mut file) = file else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if file
        .seek(SeekFrom::Start(len.saturating_sub(TAIL)))
        .is_err()
    {
        return String::new();
    }
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// Clean take: exit 0, or any exit after we asked the child to stop.
///
/// `pw-record` catches SIGINT, finalizes the WAV, and exits 1. That is not a
/// signal death, so treating only SIGINT/SIGTERM/SIGKILL as success skipped
/// `on_stop` after every real Stop click.
/// Non-zero exit without our interrupt is still an error.
fn recording_finished_ok(status: std::process::ExitStatus, requested_stop: bool) -> bool {
    status.success() || requested_stop
}

#[cfg(test)]
mod tests {
    /// A recorder that prints more than a pipe holds must not stall.
    #[cfg(unix)]
    #[test]
    fn a_noisy_recorder_is_not_stalled_by_its_own_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::new();
        // 200 kB of warnings, then the last line, then exit 3.
        let script = "i=0; while [ $i -lt 2000 ]; do printf '%0100d\\n' 0 >&2; i=$((i+1)); done; echo last-line >&2; exit 3";
        rec.start_with(
            dir.path(),
            &dir.path().join("n.md"),
            "sh",
            &["-c".to_string(), script.to_string()],
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let stopped = loop {
            if let Some(s) = rec.try_reap().unwrap() {
                break s;
            }
            assert!(Instant::now() < deadline, "the recorder stalled");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(!stopped.ok);
        assert!(
            stopped.message.ends_with("last-line"),
            "{}",
            stopped.message
        );
        assert!(stopped.message.len() <= 4096);
    }

    use super::*;

    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;

    #[test]
    fn audio_dir_is_dot_audio_under_vault() {
        assert_eq!(
            audio_dir(Path::new("/home/u/Notes")),
            PathBuf::from("/home/u/Notes/.audio")
        );
    }

    #[test]
    fn note_stem_strips_md() {
        assert_eq!(
            note_stem(Path::new("/Notes/2026-09-14-190831-a3f2.md")),
            Some("2026-09-14-190831-a3f2")
        );
    }

    #[test]
    fn note_stem_none_without_file_name() {
        assert_eq!(note_stem(Path::new("")), None);
    }

    #[test]
    fn audio_path_joins_stem_wav() {
        assert_eq!(
            audio_path(
                Path::new("/Notes"),
                Path::new("/Notes/2026-09-14-190831-a3f2.md")
            ),
            PathBuf::from("/Notes/.audio/2026-09-14-190831-a3f2.wav")
        );
    }

    #[test]
    fn audio_path_uses_filename_not_parent_dirs() {
        assert_eq!(
            audio_path(Path::new("/Notes"), Path::new("/Notes/projects/idea.md")),
            PathBuf::from("/Notes/.audio/idea.wav")
        );
    }

    #[test]
    fn pw_record_program_is_pw_record() {
        assert_eq!(pw_record_program(), "pw-record");
    }

    #[test]
    fn pw_record_args_match_voxtype_wav() {
        let wav = Path::new("/Notes/.audio/2026-09-14-190831-a3f2.wav");
        assert_eq!(
            pw_record_args(wav),
            vec![
                "--rate".to_string(),
                "16000".to_string(),
                "--channels".to_string(),
                "1".to_string(),
                "--format".to_string(),
                "s16".to_string(),
                "--container".to_string(),
                "wav".to_string(),
                "/Notes/.audio/2026-09-14-190831-a3f2.wav".to_string(),
            ]
        );
    }

    fn write_pcm16_mono_wav(path: &Path, samples: &[i16]) {
        let data_bytes = (samples.len() * 2) as u32;
        let mut buf = Vec::new();
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&16000u32.to_le_bytes());
        buf.extend_from_slice(&32000u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for sample in samples {
            buf.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, buf).unwrap();
    }

    #[test]
    fn wav_is_silent_when_every_sample_is_zero() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("silent.wav");
        write_pcm16_mono_wav(&wav, &[0, 0, 0, 0]);
        assert!(crate::chunk::wav_is_silent(&wav).unwrap());
    }

    #[test]
    fn wav_is_not_silent_when_a_sample_has_level() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("speech.wav");
        write_pcm16_mono_wav(&wav, &[0, 0, 1200, 0]);
        assert!(!crate::chunk::wav_is_silent(&wav).unwrap());
    }

    #[test]
    fn wav_tail_level_uses_the_latest_samples() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("speech.wav");
        let mut samples = vec![0i16; 100];
        samples.push(20000);
        samples.extend(std::iter::repeat_n(0, 20));
        write_pcm16_mono_wav(&wav, &samples);
        assert!(wav_tail_level(&wav, 8).unwrap() < 0.01);
        let level = wav_tail_level(&wav, 40).unwrap();
        assert!(level > 0.5, "{level}");
    }

    #[test]
    fn wav_tail_level_missing_file_is_none() {
        assert!(wav_tail_level(Path::new("/no/such/notataka-wav.wav"), 8).is_none());
    }

    #[test]
    fn successful_child_with_silent_wav_is_not_a_take() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let wav = audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        write_pcm16_mono_wav(&wav, &[0, 0, 0, 0]);
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "true", &[]).unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("true should exit");
        assert!(
            !stopped.ok,
            "digital silence must not look like speech: {stopped:?}"
        );
        assert_eq!(stopped.message, silent_recording_message());
    }

    #[test]
    fn clean_stop_before_the_wav_exists_is_not_a_take() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "true", &[]).unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("true should exit");
        assert!(!stopped.ok, "{stopped:?}");
        assert_eq!(stopped.message, empty_recording_message());
        assert!(crate::ramble::discard_take(stopped.ok, &stopped.message));
    }

    #[test]
    fn successful_child_with_audio_wav_is_a_take() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let wav = audio_path(dir.path(), &note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        write_pcm16_mono_wav(&wav, &[0, 800, -900, 0]);
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "true", &[]).unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("true should exit");
        assert!(stopped.ok, "non-silent WAV is a good take: {stopped:?}");
    }

    #[test]
    fn format_elapsed_zero() {
        assert_eq!(format_elapsed(Duration::ZERO), "0:00");
    }

    #[test]
    fn format_elapsed_five_seconds() {
        assert_eq!(format_elapsed(Duration::from_secs(5)), "0:05");
    }

    #[test]
    fn format_elapsed_one_minute_two() {
        assert_eq!(format_elapsed(Duration::from_secs(62)), "1:02");
    }

    #[test]
    fn format_elapsed_twelve_minutes() {
        assert_eq!(format_elapsed(Duration::from_secs(723)), "12:03");
    }

    fn sleep_args() -> (&'static str, Vec<String>) {
        ("sleep", vec!["30".to_string()])
    }

    /// What pw-record would have written: a stop with no audio is not a take.
    fn speech_wav(vault: &Path, note: &Path) {
        let wav = audio_path(vault, note);
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        write_pcm16_mono_wav(&wav, &[0, 800, -900, 0]);
    }

    /// Fake `wpctl`: `get-volume` reports the mute state kept in `muted`,
    /// `set-mute` updates it; every call is appended to `calls`.
    #[cfg(unix)]
    fn fake_wpctl(dir: &Path, muted: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let state = dir.join("muted");
        let calls = dir.join("calls");
        std::fs::write(&state, if muted { "1" } else { "0" }).unwrap();
        let bin = dir.join("wpctl");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\n\
                 echo \"$@\" >> '{calls}'\n\
                 case \"$1\" in\n\
                 get-volume) if [ \"$(cat '{state}')\" = 1 ]; then echo 'Volume: 0.40 [MUTED]'; else echo 'Volume: 0.40'; fi ;;\n\
                 set-mute) printf %s \"$3\" > '{state}' ;;\n\
                 esac\n",
                calls = calls.display(),
                state = state.display(),
            ),
        )
        .unwrap();
        let mut perms = std::fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).unwrap();
        wait_until_executable(&bin);
        std::fs::write(&calls, "").unwrap();
        bin
    }

    /// A child forked by a parallel test can briefly inherit our write handle
    /// to a fresh script, and exec then fails with "Text file busy"; the fake
    /// `wpctl` would read as "not muted". Once one exec works, later ones do.
    #[cfg(unix)]
    fn wait_until_executable(bin: &Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match Command::new(bin).stdout(Stdio::null()).status() {
                Ok(_) => return,
                Err(err) if err.raw_os_error() == Some(26) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(err) => panic!("fake {} would not run: {err}", bin.display()),
            }
        }
    }

    #[cfg(unix)]
    fn wpctl_state(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("muted")).unwrap()
    }

    #[cfg(unix)]
    fn wpctl_calls(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("calls")).unwrap_or_default()
    }

    #[cfg(unix)]
    #[test]
    fn recording_unmutes_muted_mic_and_remutes_on_stop() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wpctl = fake_wpctl(bin_dir.path(), true);
        let mut rec = Recorder::with_mic_program(wpctl.to_str().unwrap());
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap();
        assert_eq!(wpctl_state(bin_dir.path()), "0");
        rec.stop().unwrap();
        assert_eq!(wpctl_state(bin_dir.path()), "1");
    }

    #[cfg(unix)]
    #[test]
    fn recording_leaves_unmuted_mic_alone() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wpctl = fake_wpctl(bin_dir.path(), false);
        let mut rec = Recorder::with_mic_program(wpctl.to_str().unwrap());
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap();
        rec.stop().unwrap();
        assert_eq!(wpctl_state(bin_dir.path()), "0");
        assert!(!wpctl_calls(bin_dir.path()).contains("set-mute"));
    }

    #[cfg(unix)]
    #[test]
    fn mic_is_remuted_when_recorder_exits_on_its_own() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wpctl = fake_wpctl(bin_dir.path(), true);
        let mut rec = Recorder::with_mic_program(wpctl.to_str().unwrap());
        rec.start_with(dir.path(), &dir.path().join("n.md"), "true", &[])
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while rec.try_reap().unwrap().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(wpctl_state(bin_dir.path()), "1");
    }

    #[cfg(unix)]
    #[test]
    fn mic_is_remuted_when_recorder_fails_to_start() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wpctl = fake_wpctl(bin_dir.path(), true);
        let mut rec = Recorder::with_mic_program(wpctl.to_str().unwrap());
        rec.start_with(
            dir.path(),
            &dir.path().join("n.md"),
            "notataka-pw-record-missing-xyz",
            &[],
        )
        .unwrap_err();
        assert_eq!(wpctl_state(bin_dir.path()), "1");
    }

    /// A muted mic stays muted when the user turned unmuting off.
    #[cfg(unix)]
    #[test]
    fn a_muted_mic_is_not_unmuted_when_the_setting_is_off() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wpctl = fake_wpctl(bin_dir.path(), true);
        let mut rec = Recorder::with_mic_program(wpctl.to_str().unwrap());
        rec.set_unmute_mic(false);
        let (program, args) = sleep_args();
        let err = rec
            .start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap_err();
        assert_eq!(err.to_string(), MIC_MUTED_MESSAGE);
        assert!(!rec.is_recording());
        assert_eq!(wpctl_state(bin_dir.path()), "1");
        assert!(!wpctl_calls(bin_dir.path()).contains("set-mute"));
    }

    /// The unmute is written down for the length of the take.
    #[cfg(unix)]
    #[test]
    fn the_unmute_marker_lives_exactly_as_long_as_the_take() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("state").join("mic-unmuted");
        let wpctl = fake_wpctl(bin_dir.path(), true);
        let mut rec =
            Recorder::with_mic_program(wpctl.to_str().unwrap()).with_mic_marker(marker.clone());
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            std::process::id().to_string()
        );
        rec.stop().unwrap();
        assert!(!marker.exists());
        assert_eq!(wpctl_state(bin_dir.path()), "1");
    }

    /// A Notataka that died mid-take left the mic live; the next one mutes it.
    #[cfg(unix)]
    #[test]
    fn a_crashed_takes_unmute_is_undone() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("mic-unmuted");
        let wpctl = fake_wpctl(bin_dir.path(), false);
        let program = wpctl.to_str().unwrap();
        // No marker: nothing to undo, the user's unmuted mic is left alone.
        assert!(!remute_after_crash(&marker, program));
        assert_eq!(wpctl_state(bin_dir.path()), "0");
        // A marker from a process that is gone.
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let dead = gone.id();
        gone.wait().unwrap();
        std::fs::write(&marker, dead.to_string()).unwrap();
        assert!(remute_after_crash(&marker, program));
        assert_eq!(wpctl_state(bin_dir.path()), "1");
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_live_takes_marker_is_left_alone() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("mic-unmuted");
        let wpctl = fake_wpctl(bin_dir.path(), false);
        let mut other = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        std::fs::write(&marker, other.id().to_string()).unwrap();
        assert!(!remute_after_crash(&marker, wpctl.to_str().unwrap()));
        assert!(marker.exists());
        assert_eq!(wpctl_state(bin_dir.path()), "0");
        other.kill().unwrap();
        other.wait().unwrap();
    }

    /// A take that follows a crash restores the user's muted state at its end.
    #[cfg(unix)]
    #[test]
    fn a_take_after_a_crash_ends_with_the_mic_muted_again() {
        let bin_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("mic-unmuted");
        let wpctl = fake_wpctl(bin_dir.path(), false);
        std::fs::write(&marker, "0").unwrap();
        let mut rec =
            Recorder::with_mic_program(wpctl.to_str().unwrap()).with_mic_marker(marker.clone());
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap();
        assert_eq!(wpctl_state(bin_dir.path()), "0");
        rec.stop().unwrap();
        assert_eq!(wpctl_state(bin_dir.path()), "1");
        assert!(!marker.exists());
    }

    #[test]
    fn recording_works_without_wpctl() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::with_mic_program("notataka-wpctl-missing-xyz");
        speech_wav(dir.path(), &dir.path().join("n.md"));
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &dir.path().join("n.md"), program, &args)
            .unwrap();
        assert!(rec.stop().unwrap().unwrap().ok);
    }

    #[test]
    fn start_creates_audio_directory() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("2026-09-14-190831-a3f2.md");
        let mut rec = Recorder::new();
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &note, program, &args).unwrap();
        assert!(audio_dir(dir.path()).is_dir());
        rec.stop().unwrap();
    }

    #[test]
    fn start_does_not_require_note_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("scratch.md");
        assert!(!note.exists());
        let mut rec = Recorder::new();
        let (program, args) = sleep_args();
        let target = rec.start_with(dir.path(), &note, program, &args).unwrap();
        assert!(!note.exists());
        assert_eq!(target.stem, "scratch");
        assert_eq!(target.note_path, note);
        assert_eq!(target.wav_path, dir.path().join(".audio/scratch.wav"));
        rec.stop().unwrap();
    }

    #[test]
    fn stop_waits_until_child_exits() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        speech_wav(dir.path(), &note);
        let mut rec = Recorder::new();
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &note, program, &args).unwrap();
        assert!(rec.is_recording());
        let stopped = rec.stop().unwrap();
        assert!(stopped.is_some());
        assert!(stopped.unwrap().ok);
        assert!(!rec.is_recording());
    }

    #[test]
    fn elapsed_increases_while_recording() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &note, program, &args).unwrap();
        let first = rec.elapsed();
        std::thread::sleep(Duration::from_millis(50));
        let second = rec.elapsed();
        assert!(second > first);
        rec.stop().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn interrupt_pid_sends_sigint_not_sigkill() {
        use std::os::unix::process::CommandExt;
        use std::os::unix::process::ExitStatusExt;
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        cmd.process_group(0);
        // As the recorder starts its child: SIGINT at its default, even
        // when this test run inherited it as ignored.
        unsafe {
            cmd.pre_exec(crate::signals::stop_with_parent);
        }
        let mut child = cmd.spawn().unwrap();
        crate::signals::interrupt(child.id()).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(2));
    }

    #[test]
    fn start_fails_when_program_missing() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        let err = rec
            .start_with(dir.path(), &note, "notataka-pw-record-missing-xyz", &[])
            .unwrap_err();
        assert!(!rec.is_recording());
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn start_fails_if_already_recording() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        let (program, args) = sleep_args();
        rec.start_with(dir.path(), &note, program, &args).unwrap();
        let err = rec
            .start_with(dir.path(), &note, program, &args)
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        rec.stop().unwrap();
    }

    #[test]
    fn format_elapsed_one_minute_five_and_one_hour() {
        assert_eq!(format_elapsed(Duration::from_secs(65)), "1:05");
        assert_eq!(format_elapsed(Duration::from_secs(3600)), "60:00");
    }

    fn reap_until_done(rec: &mut Recorder) -> std::io::Result<Option<StoppedRecording>> {
        for _ in 0..50 {
            match rec.try_reap() {
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                other => return other,
            }
        }
        rec.try_reap()
    }

    #[test]
    fn try_reap_nonzero_exit_is_error() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "sh", &["-c".into(), "exit 1".into()])
            .unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("child should exit");
        assert!(
            !stopped.ok,
            "nonzero exit must not be a successful take: {stopped:?}"
        );
        assert!(!rec.is_recording());
        assert!(audio_dir(dir.path()).is_dir(), "keep the WAV directory");
    }

    #[test]
    fn stop_nonzero_exit_is_error() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "sh", &["-c".into(), "exit 1".into()])
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let stopped = rec.stop().unwrap().expect("stop should reap");
        assert!(
            !stopped.ok,
            "exit 1 must not be a successful take: {stopped:?}"
        );
        assert!(!rec.is_recording());
    }

    #[test]
    fn reap_includes_stderr_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        rec.start_with(
            dir.path(),
            &note,
            "sh",
            &["-c".into(), "echo boom >&2; exit 1".into()],
        )
        .unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("child should exit");
        assert!(!stopped.ok);
        assert!(
            stopped.message.contains("boom"),
            "stderr should be in the message, got {}",
            stopped.message
        );
    }

    #[test]
    fn force_kill_is_not_a_successful_take() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "sleep", &["30".into()])
            .unwrap();
        let stopped = rec.force_kill().unwrap().expect("killed child");
        assert!(
            !stopped.ok,
            "force_kill must not look like a good take: {stopped:?}"
        );
        assert!(!rec.is_recording());
    }

    #[test]
    fn interrupt_then_force_kill_is_success() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        speech_wav(dir.path(), &note);
        let mut rec = Recorder::new();
        rec.start_with(
            dir.path(),
            &note,
            "sh",
            &[
                "-c".into(),
                r#"trap "" INT TERM; while :; do :; done"#.into(),
            ],
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        rec.interrupt().unwrap();
        assert!(rec.is_recording(), "trap should keep the child alive");
        let stopped = rec.force_kill().unwrap().expect("killed child");
        assert!(
            stopped.ok,
            "requested_stop + force_kill (SIGKILL) is a successful take: {stopped:?}"
        );
        assert!(!rec.is_recording());
    }

    #[test]
    fn interrupt_when_child_exits_1_like_pw_record_is_success() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        speech_wav(dir.path(), &note);
        let mut rec = Recorder::new();
        rec.start_with(
            dir.path(),
            &note,
            "sh",
            &["-c".into(), r#"trap "exit 1" INT; sleep 30"#.into()],
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        rec.interrupt().unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("child should exit after SIGINT");
        assert!(
            stopped.ok,
            "pw-record catches SIGINT and exits 1; that is a successful stop: {stopped:?}"
        );
        assert!(!rec.is_recording());
    }

    #[test]
    fn interrupt_then_try_reap_is_success() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        speech_wav(dir.path(), &note);
        let mut rec = Recorder::new();
        rec.start_with(dir.path(), &note, "sleep", &["30".into()])
            .unwrap();
        rec.interrupt().unwrap();
        let stopped = reap_until_done(&mut rec)
            .unwrap()
            .expect("child should exit after SIGINT");
        assert!(stopped.ok, "SIGINT stop is a successful take");
        assert_eq!(stopped.target.stem, "n");
        assert!(!rec.is_recording());
    }

    #[test]
    fn stop_kills_child_that_ignores_sigint() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("n.md");
        speech_wav(dir.path(), &note);
        let mut rec = Recorder::new();
        rec.start_with(
            dir.path(),
            &note,
            "sh",
            &[
                "-c".into(),
                r#"trap "" INT TERM; while :; do :; done"#.into(),
            ],
        )
        .unwrap();
        // Let the shell install the trap before we SIGINT.
        std::thread::sleep(Duration::from_millis(50));
        let stopped = rec.stop().unwrap().expect("stop must reap");
        assert!(
            stopped.ok,
            "our SIGKILL after the stop timeout is a successful take: {stopped:?}"
        );
        assert!(!rec.is_recording());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parent_death_signal_is_sigint() {
        crate::signals::stop_with_parent().unwrap();
        assert_eq!(
            crate::signals::parent_death_signal().unwrap(),
            Some(libc::SIGINT)
        );
    }
}
