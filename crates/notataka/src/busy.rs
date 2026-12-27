//! Which notes have work in flight in this process (recording, transcription,
//! cleanup). A note with any entry is locked in every open editor.
//! Entries live in guards held next to the job, so a finished, failed, or
//! cancelled job unlocks the note, and a crash leaves nothing locked.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Recording,
    Transcribing,
    CleaningUp,
}

pub fn pill_text(kind: Busy) -> &'static str {
    match kind {
        Busy::Recording => "Recording… this note unlocks when the transcript lands",
        Busy::Transcribing => "Transcribing… editing resumes when the words land",
        Busy::CleaningUp => "Cleaning up… editing resumes when it is done",
    }
}

thread_local! {
    static ENTRIES: RefCell<Vec<(u64, PathBuf, Busy)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

/// The newest job on `path`, if any.
pub fn busy_kind(path: &Path) -> Option<Busy> {
    ENTRIES.with(|e| {
        e.borrow()
            .iter()
            .rev()
            .find(|(_, p, _)| p == path)
            .map(|(_, _, k)| *k)
    })
}

pub fn is_busy(path: &Path) -> bool {
    busy_kind(path).is_some()
}

/// Registered while alive. Dropping it unlocks the note (if nothing else holds it).
pub struct BusyGuard {
    id: u64,
}

impl BusyGuard {
    pub fn new(path: &Path, kind: Busy) -> Self {
        let id = NEXT.with(|n| {
            let id = n.get();
            n.set(id + 1);
            id
        });
        ENTRIES.with(|e| e.borrow_mut().push((id, path.to_path_buf(), kind)));
        crate::editor::refresh_locks();
        Self { id }
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        ENTRIES.with(|e| e.borrow_mut().retain(|(id, _, _)| *id != self.id));
        crate::editor::refresh_locks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_busy_while_any_guard_lives_and_shows_the_newest_job() {
        let path = Path::new("/tmp/notataka-busy-test.md");
        assert!(!is_busy(path));
        let transcribing = BusyGuard::new(path, Busy::Transcribing);
        assert_eq!(busy_kind(path), Some(Busy::Transcribing));
        let cleanup = BusyGuard::new(path, Busy::CleaningUp);
        assert_eq!(busy_kind(path), Some(Busy::CleaningUp));
        drop(transcribing);
        assert_eq!(busy_kind(path), Some(Busy::CleaningUp));
        drop(cleanup);
        assert!(!is_busy(path));
    }

    #[test]
    fn every_kind_has_a_text() {
        for kind in [Busy::Recording, Busy::Transcribing, Busy::CleaningUp] {
            assert!(pill_text(kind).contains('…'));
        }
    }
}
