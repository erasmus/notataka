use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::recorder::{audio_dir, note_stem};

pub const PIECE_SECS: usize = 60;
pub const MAX_SINGLE_SECS: usize = 75;
pub const SEARCH_SECS: usize = 5;
const WINDOW_MS: usize = 200;

pub struct Pcm {
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// Where the samples of a RIFF/WAVE, format 1, 16-bit file are.
struct PcmExtent {
    rate: u32,
    start: u64,
    /// In bytes, always even.
    len: u64,
}

/// Reads only the chunk headers, so the length of an hour-long take costs
/// nothing. `None` when it is not a 16-bit PCM WAV.
fn pcm_extent(wav: &mut (impl Read + Seek)) -> io::Result<Option<PcmExtent>> {
    let file_len = wav.seek(SeekFrom::End(0))?;
    wav.seek(SeekFrom::Start(0))?;
    let mut riff = [0u8; 12];
    if file_len < 12 {
        return Ok(None);
    }
    wav.read_exact(&mut riff)?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Ok(None);
    }
    let mut at = 12u64;
    let mut rate = None;
    while at + 8 <= file_len {
        wav.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 8];
        wav.read_exact(&mut head)?;
        let size = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
        let start = at + 8;
        let end = (start + size).min(file_len);
        match &head[0..4] {
            b"fmt " => {
                let mut fmt = [0u8; 16];
                if end - start < 16 {
                    return Ok(None);
                }
                wav.read_exact(&mut fmt)?;
                let is_pcm = u16::from_le_bytes([fmt[0], fmt[1]]) == 1;
                let is_s16 = u16::from_le_bytes([fmt[14], fmt[15]]) == 16;
                rate = (is_pcm && is_s16)
                    .then(|| u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]));
            }
            b"data" => {
                // A recorder that was killed never patches the data length (it
                // stays 0) and a still-growing file reports less than is on disk.
                // The PCM bytes are there either way, so read to end of file.
                let end = if size == 0 { file_len } else { end };
                let len = end - start;
                return Ok(rate.map(|rate| PcmExtent {
                    rate,
                    start,
                    len: len - len % 2,
                }));
            }
            _ => {}
        }
        at = end + size % 2;
    }
    Ok(None)
}

fn not_pcm() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not a 16-bit PCM WAV")
}

/// The same for bytes in memory. Returns (rate, raw data bytes).
pub fn parse_pcm_s16(data: &[u8]) -> Option<(u32, &[u8])> {
    let extent = pcm_extent(&mut io::Cursor::new(data)).ok()??;
    let start = extent.start as usize;
    Some((extent.rate, &data[start..start + extent.len as usize]))
}

/// Whether every sample is zero. Stops at the first one that is not, so a
/// take with sound in it is answered from its first block.
pub fn wav_is_silent(path: &Path) -> io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let Some(extent) = pcm_extent(&mut file)? else {
        return Ok(false);
    };
    file.seek(SeekFrom::Start(extent.start))?;
    let mut samples = file.take(extent.len);
    let mut block = vec![0u8; 64 * 1024];
    loop {
        match samples.read(&mut block)? {
            0 => return Ok(true),
            n if block[..n].iter().any(|b| *b != 0) => return Ok(false),
            _ => {}
        }
    }
}

pub fn read_pcm_s16(path: &Path) -> io::Result<Pcm> {
    let bytes = std::fs::read(path)?;
    let (rate, data) = parse_pcm_s16(&bytes).ok_or_else(not_pcm)?;
    let samples = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes([s[0], s[1]]))
        .collect();
    Ok(Pcm { rate, samples })
}

pub fn write_pcm_s16(path: &Path, rate: u32, samples: &[i16]) -> io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    let mut file = std::fs::File::create(path)?;
    file.write_all(&out)
}

pub fn wav_duration(path: &Path) -> io::Result<Duration> {
    let extent = pcm_extent(&mut std::fs::File::open(path)?)?.ok_or_else(not_pcm)?;
    if extent.rate == 0 {
        return Ok(Duration::ZERO);
    }
    let samples = extent.len / 2;
    Ok(Duration::from_secs_f64(
        samples as f64 / f64::from(extent.rate),
    ))
}

/// Cut points as (start, end) sample indexes. `rms_at(start, len)` is the
/// loudness of a window; the cut goes to the quietest window near each 60 s mark.
pub fn piece_bounds(
    total: usize,
    rate: u32,
    rms_at: impl Fn(usize, usize) -> f64,
) -> Vec<(usize, usize)> {
    let rate = rate as usize;
    let max_single = MAX_SINGLE_SECS * rate;
    if total <= max_single || rate == 0 {
        return vec![(0, total)];
    }
    let target = PIECE_SECS * rate;
    let search = SEARCH_SECS * rate;
    let window = rate * WINDOW_MS / 1000;
    let step = (window / 2).max(1);
    let mut out = Vec::new();
    let mut pos = 0usize;
    while total - pos > max_single {
        let nominal = pos + target;
        let lo = nominal.saturating_sub(search).max(pos + window);
        let hi = (nominal + search).min(total - window);
        let mut best = nominal;
        let mut best_rms = f64::INFINITY;
        let mut start = lo;
        while start <= hi {
            let rms = rms_at(start, window);
            if rms < best_rms {
                best_rms = rms;
                best = start + window / 2;
            }
            start += step;
        }
        out.push((pos, best));
        pos = best;
    }
    out.push((pos, total));
    out
}

fn rms(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len() as f64).sqrt()
}

pub fn chunk_dir(vault_root: &Path, note_path: &Path) -> PathBuf {
    let stem = note_stem(note_path).unwrap_or("note");
    audio_dir(vault_root).join(".chunks").join(stem)
}

/// Writes `00.wav`, `01.wav`, … into `out_dir` and returns them in order.
pub fn split_wav(wav: &Path, out_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let pcm = read_pcm_s16(wav)?;
    let bounds = piece_bounds(pcm.samples.len(), pcm.rate, |start, len| {
        rms(&pcm.samples[start..(start + len).min(pcm.samples.len())])
    });
    std::fs::create_dir_all(out_dir)?;
    let mut paths = Vec::with_capacity(bounds.len());
    for (i, (a, b)) in bounds.iter().enumerate() {
        let path = out_dir.join(format!("{i:02}.wav"));
        write_pcm_s16(&path, pcm.rate, &pcm.samples[*a..*b])?;
        paths.push(path);
    }
    Ok(paths)
}

/// Drop a sentence when it equals the previous two (Whisper's repeat loop).
pub fn collapse_repeats(text: &str) -> String {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        current.push(c);
        let ends =
            matches!(c, '.' | '!' | '?') && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
        if ends {
            sentences.push(current.trim().to_string());
            current.clear();
        }
        i += 1;
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }
    let mut kept: Vec<String> = Vec::with_capacity(sentences.len());
    for s in sentences {
        let n = kept.len();
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        if n >= 2 && same(&kept[n - 1], &s) && same(&kept[n - 2], &s) {
            continue;
        }
        kept.push(s);
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn tone(rate: u32, secs: f64, amp: i16) -> Vec<i16> {
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .map(|i| if i % 40 < 20 { amp } else { -amp })
            .collect()
    }

    #[test]
    fn wav_round_trips_through_writer_and_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        let samples = tone(16000, 0.5, 1000);
        write_pcm_s16(&path, 16000, &samples).unwrap();
        let pcm = read_pcm_s16(&path).unwrap();
        assert_eq!(pcm.rate, 16000);
        assert_eq!(pcm.samples, samples);
    }

    #[test]
    fn short_file_is_one_piece() {
        let bounds = piece_bounds(30 * 16000, 16000, |_, _| 1.0);
        assert_eq!(bounds, vec![(0, 30 * 16000)]);
    }

    #[test]
    fn seventy_five_seconds_is_still_one_piece() {
        let bounds = piece_bounds(75 * 16000, 16000, |_, _| 1.0);
        assert_eq!(bounds.len(), 1);
    }

    #[test]
    fn hundred_seconds_is_two_pieces_between_15_and_75_seconds() {
        let rate = 16000usize;
        let bounds = piece_bounds(100 * rate, rate as u32, |_, _| 1.0);
        assert_eq!(bounds.len(), 2);
        for (a, b) in &bounds {
            let secs = (b - a) / rate;
            assert!((15..=75).contains(&secs), "piece {a}..{b} is {secs}s");
        }
        assert_eq!(bounds[0].0, 0);
        assert_eq!(bounds[1].1, 100 * rate);
        assert_eq!(bounds[0].1, bounds[1].0);
    }

    #[test]
    fn piece_bounds_prefers_quiet_window() {
        let rate = 16000usize;
        // Loud everywhere except a 1 s gap starting at 62 s.
        let quiet_start = 62 * rate;
        let quiet_end = 63 * rate;
        let rms = move |start: usize, len: usize| {
            if start >= quiet_start && start + len <= quiet_end {
                0.0
            } else {
                1000.0
            }
        };
        let bounds = piece_bounds(120 * rate, rate as u32, rms);
        let cut = bounds[0].1;
        assert!(
            cut >= quiet_start && cut <= quiet_end,
            "cut {cut} not in the quiet gap"
        );
    }

    #[test]
    fn split_wav_writes_pieces_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("long.wav");
        write_pcm_s16(&wav, 16000, &tone(16000, 130.0, 500)).unwrap();
        let out = dir.path().join("pieces");
        let pieces = split_wav(&wav, &out).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].file_name().unwrap(), "00.wav");
        assert_eq!(pieces[1].file_name().unwrap(), "01.wav");
        let a = read_pcm_s16(&pieces[0]).unwrap().samples.len();
        let b = read_pcm_s16(&pieces[1]).unwrap().samples.len();
        assert_eq!(a + b, 130 * 16000);
    }

    #[test]
    fn killed_recorder_header_with_zero_data_length_still_yields_samples() {
        // pw-record killed mid-write leaves the data chunk length at 0 while the
        // PCM bytes are all there. Those bytes must count, or a spoken take is
        // judged silent and thrown away.
        let mut bytes = Vec::new();
        let samples: Vec<i16> = (0..16000).map(|i| ((i % 200) as i16 - 100) * 50).collect();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k.wav");
        write_pcm_s16(&path, 16000, &samples).unwrap();
        bytes.extend_from_slice(&std::fs::read(&path).unwrap());
        bytes[4..8].copy_from_slice(&0u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&0u32.to_le_bytes());
        let (rate, data) = parse_pcm_s16(&bytes).expect("still a PCM wav");
        assert_eq!(rate, 16000);
        assert_eq!(data.len(), samples.len() * 2);
        std::fs::write(&path, &bytes).unwrap();
        assert!(!wav_is_silent(&path).unwrap());
    }

    /// The stop of a long take must not read it through.
    #[test]
    fn length_and_sound_are_known_without_reading_the_whole_take() {
        struct Counting<'a>(io::Cursor<&'a [u8]>, usize);
        impl Read for Counting<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += n;
                Ok(n)
            }
        }
        impl Seek for Counting<'_> {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                self.0.seek(to)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("t.wav");
        write_pcm_s16(&wav, 16000, &tone(16000, 30.0, 500)).unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        let mut file = Counting(io::Cursor::new(&bytes), 0);
        let extent = pcm_extent(&mut file).unwrap().unwrap();
        assert_eq!((extent.rate, extent.len), (16000, 30 * 16000 * 2));
        assert!(file.1 < 100, "read {} bytes", file.1);
    }

    #[test]
    fn a_take_that_is_silent_to_the_last_sample_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("t.wav");
        // More than one read block, with sound only at the very end.
        let mut samples = vec![0i16; 50_000];
        write_pcm_s16(&wav, 16000, &samples).unwrap();
        assert!(wav_is_silent(&wav).unwrap());
        samples.push(1);
        write_pcm_s16(&wav, 16000, &samples).unwrap();
        assert!(!wav_is_silent(&wav).unwrap());
    }

    #[test]
    fn wav_duration_reads_three_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("t.wav");
        write_pcm_s16(&wav, 16000, &tone(16000, 3.0, 500)).unwrap();
        assert_eq!(wav_duration(&wav).unwrap().as_secs(), 3);
    }

    #[test]
    fn collapse_repeats_keeps_two_copies() {
        assert_eq!(
            collapse_repeats("I see. I see. I see. I see. Done."),
            "I see. I see. Done."
        );
    }

    #[test]
    fn collapse_repeats_leaves_normal_speech_alone() {
        let text = "First thing. Second thing. First thing. Third thing.";
        assert_eq!(collapse_repeats(text), text);
    }

    #[test]
    fn chunk_dir_is_under_audio_dot_chunks() {
        assert_eq!(
            chunk_dir(Path::new("/v"), Path::new("/v/2026-01-01-000000-abcd.md")),
            Path::new("/v/.audio/.chunks/2026-01-01-000000-abcd")
        );
    }
}
