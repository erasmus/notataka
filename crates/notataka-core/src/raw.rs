use std::path::Path;

pub const TRANSCRIBING_MARKER: &str = "Transcribing…";
const PLACEHOLDER_PREFIX: &str = "Ramble ";

pub fn ramble_placeholder_title(now: chrono::DateTime<chrono::Local>) -> String {
    format!("{PLACEHOLDER_PREFIX}{}", now.format("%Y-%m-%d %H:%M"))
}

/// Placeholder title and transcript timestamp for a take starting now.
pub fn ramble_placeholder_now() -> (String, String) {
    let now = chrono::Local::now();
    (
        ramble_placeholder_title(now),
        crate::transcribe::format_transcript_timestamp(now),
    )
}

/// Exactly `Ramble YYYY-MM-DD HH:MM`.
pub fn is_ramble_placeholder(h1: &str) -> bool {
    let Some(rest) = h1.strip_prefix(PLACEHOLDER_PREFIX) else {
        return false;
    };
    crate::transcribe::is_stamp(rest)
}

fn has_h2(body: &str, heading: &str) -> bool {
    body.lines().any(|l| l.trim_end() == heading)
}

/// A transcript that has not been processed yet.
pub fn is_raw_note(body: &str) -> bool {
    crate::transcribe::has_transcript_heading(body)
        && !has_h2(body, "## Summary")
        && !body
            .lines()
            .any(|l| l.trim_start().starts_with("<!-- cleanup:"))
}

pub fn raw_note_body(title: &str, header: &str) -> String {
    format!(
        "# {title}\n\n{}\n",
        crate::transcribe::format_transcript_section(header, TRANSCRIBING_MARKER)
    )
}

const FAILED_PREFIX: &str = "Transcription failed: ";

/// The transcript section holds a failure line instead of spoken text.
pub fn has_failed_transcript(body: &str) -> bool {
    body.lines().any(|l| l.starts_with(FAILED_PREFIX))
}

/// The header written at Stop: the start header with its `0:00` length replaced
/// by the real take length, so the time stays the time the ramble began.
pub fn stop_header(start_header: &str, duration: std::time::Duration) -> String {
    let length = crate::recorder::format_elapsed(duration);
    match start_header.rsplit_once(" · ") {
        Some((time, _)) => format!("{time} · {length}"),
        None => format!("{start_header} · {length}"),
    }
}

pub fn transcribe_failed_body_line(reason: &str, note_path: &Path) -> String {
    format!(
        "{FAILED_PREFIX}{reason}. Run `notataka transcribe {}` to retry.",
        shell_quoted(&note_path.display().to_string())
    )
}

/// `text` as one shell word: as it is when it holds only safe characters,
/// otherwise in single quotes, so a path with a space can be pasted.
pub fn shell_quoted(text: &str) -> String {
    let safe = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@%".contains(c));
    if safe {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The failure line when there is no recording left to retry from.
pub fn transcribe_lost_body_line(reason: &str) -> String {
    format!("{FAILED_PREFIX}{reason}.")
}

/// What replaces the `Transcribing…` marker after a failed transcribe: the
/// words already recognised, if any, then the failure line.
pub fn transcribe_failed_text(partial: &str, reason: &str, note_path: &Path) -> String {
    let line = transcribe_failed_body_line(reason, note_path);
    match partial.trim() {
        "" => line,
        words => format!("{words}\n\n{line}"),
    }
}

/// Linear peak (0..1) to a 0..1 bar height on a dB scale with a -60 dB floor,
/// like voxtype's meter, so a quiet room still shows movement.
pub fn db_scale(level: f32) -> f32 {
    if level <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * level.log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Ring of recent mic peaks for the ramble waveform, plus a decaying held peak.
pub struct Waveform {
    bars: Vec<f32>,
    peak: f32,
}

impl Default for Waveform {
    fn default() -> Self {
        Self::new()
    }
}

impl Waveform {
    pub const CAPACITY: usize = 150;
    const DECAY: f32 = 0.9;

    pub fn new() -> Self {
        Self {
            bars: vec![0.0; Self::CAPACITY],
            peak: 0.0,
        }
    }

    pub fn push(&mut self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        self.bars.remove(0);
        self.bars.push(level);
        self.peak = (self.peak * Self::DECAY).max(level);
    }

    pub fn bars(&self) -> &[f32] {
        &self.bars
    }

    pub fn peak(&self) -> f32 {
        self.peak
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_retry_command_survives_a_path_with_a_space() {
        let line = transcribe_failed_body_line("boom", Path::new("/home/u/My Notes/a.md"));
        assert!(
            line.ends_with("Run `notataka transcribe '/home/u/My Notes/a.md'` to retry."),
            "{line}"
        );
        let plain = transcribe_failed_body_line("boom", Path::new("/home/u/Notes/a.md"));
        assert!(
            plain.contains("`notataka transcribe /home/u/Notes/a.md`"),
            "{plain}"
        );
        assert_eq!(shell_quoted("it's"), "'it'\\''s'");
        assert_eq!(shell_quoted(""), "''");
    }

    use super::*;
    use chrono::TimeZone;
    use std::path::Path;

    #[test]
    fn placeholder_title_is_ramble_date_time() {
        let now = chrono::Local
            .with_ymd_and_hms(2026, 9, 26, 14, 30, 5)
            .unwrap();
        assert_eq!(ramble_placeholder_title(now), "Ramble 2026-09-26 14:30");
    }

    #[test]
    fn placeholder_detection_is_exact() {
        assert!(is_ramble_placeholder("Ramble 2026-09-26 14:30"));
        assert!(!is_ramble_placeholder("Ramble notes"));
        assert!(!is_ramble_placeholder("Ramble 2026-09-26"));
        assert!(!is_ramble_placeholder("Standup"));
        assert!(!is_ramble_placeholder("Ramble 2026-09-26 14:30 extra"));
    }

    #[test]
    fn raw_note_has_transcript_and_no_summary() {
        assert!(is_raw_note("# T\n\n## Transcript\n\nh\n\nwords"));
        assert!(!is_raw_note(
            "# T\n\n## Summary\n\ns\n\n## Transcript\n\nh\n\nwords"
        ));
        assert!(!is_raw_note("# T\n\njust typing"));
        assert!(is_raw_note(&raw_note_body(
            "Ramble 2026-09-26 14:30",
            "2026-09-26 14:30 · 0:00"
        )));
    }

    #[test]
    fn raw_note_body_has_placeholder_and_marker() {
        let body = raw_note_body("Ramble 2026-09-26 14:30", "2026-09-26 14:30 · 0:00");
        assert_eq!(
            body,
            "# Ramble 2026-09-26 14:30\n\n## Transcript\n\n2026-09-26 14:30 · 0:00\n\nTranscribing…\n"
        );
        assert_eq!(crate::title_from_markdown(&body), "Ramble 2026-09-26 14:30");
    }

    #[test]
    fn set_transcript_replaces_marker_and_keeps_title() {
        let body = raw_note_body("Ramble 2026-09-26 14:30", "2026-09-26 14:30 · 0:00");
        let out = crate::set_transcript(&body, "2026-09-26 14:30 · 6:30", "spoken words");
        assert_eq!(
            out,
            "# Ramble 2026-09-26 14:30\n\n## Transcript\n\n2026-09-26 14:30 · 6:30\n\nspoken words"
        );
    }

    #[test]
    fn failed_line_is_detected() {
        let line = transcribe_failed_body_line("x", Path::new("/v/a.md"));
        assert!(has_failed_transcript(&format!(
            "# T\n\n## Transcript\n\nh\n\n{line}"
        )));
        assert!(!has_failed_transcript("# T\n\n## Transcript\n\nh\n\nwords"));
    }

    #[test]
    fn stop_header_keeps_the_start_time() {
        let start = "2026-09-26 14:30 · 0:00";
        assert_eq!(
            stop_header(start, std::time::Duration::from_secs(390)),
            "2026-09-26 14:30 · 6:30"
        );
        assert_eq!(
            stop_header("odd header", std::time::Duration::from_secs(5)),
            "odd header · 0:05"
        );
    }

    #[test]
    fn failed_line_names_reason_and_retry_command() {
        let line = transcribe_failed_body_line("voxtype exited 1", Path::new("/v/a.md"));
        assert_eq!(
            line,
            "Transcription failed: voxtype exited 1. Run `notataka transcribe /v/a.md` to retry."
        );
    }

    #[test]
    fn failed_text_keeps_the_words_already_recognised() {
        let path = Path::new("/v/a.md");
        let line = transcribe_failed_body_line("boom", path);
        assert_eq!(transcribe_failed_text("", "boom", path), line);
        let text = transcribe_failed_text("First words.", "boom", path);
        assert_eq!(text, format!("First words.\n\n{line}"));
        assert!(has_failed_transcript(&text));
    }

    #[test]
    fn db_scale_maps_minus_60_db_floor_to_full_range() {
        assert_eq!(db_scale(0.0), 0.0);
        assert_eq!(db_scale(1.0), 1.0);
        assert!((db_scale(0.001) - 0.0).abs() < 1e-6, "-60 dB is the floor");
        assert!(
            (db_scale(0.01) - 1.0 / 3.0).abs() < 1e-5,
            "-40 dB is a third up"
        );
        assert!(
            (db_scale(0.1) - 2.0 / 3.0).abs() < 1e-5,
            "-20 dB is two thirds up"
        );
    }

    #[test]
    fn waveform_keeps_last_150_and_decays_peak() {
        let mut w = Waveform::new();
        for i in 0..200 {
            w.push(if i == 194 { 1.0 } else { 0.1 });
        }
        assert_eq!(w.bars().len(), Waveform::CAPACITY);
        assert_eq!(w.bars()[0], 0.1);
        // Five frames after the spike: 0.9^5 ≈ 0.59, still above the 0.1 floor.
        assert!(
            (w.peak() - 0.9f32.powi(5)).abs() < 1e-5,
            "peak {} should be five decays from 1.0",
            w.peak()
        );
        let mut fresh = Waveform::new();
        fresh.push(1.0);
        assert_eq!(fresh.peak(), 1.0);
        fresh.push(0.0);
        assert!((fresh.peak() - 0.9).abs() < 1e-6);
    }
}
