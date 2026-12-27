use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscAction {
    Arm,
    Discard,
}

pub const ESC_ARM_WINDOW: Duration = Duration::from_secs(2);

/// First Esc arms; a second Esc inside the window discards; a later one re-arms.
pub fn ramble_esc(armed_at: Option<Instant>, now: Instant) -> EscAction {
    match armed_at {
        Some(t) if now.saturating_duration_since(t) <= ESC_ARM_WINDOW => EscAction::Discard,
        _ => EscAction::Arm,
    }
}

/// Only a digitally silent take, or one stopped before any audio was written,
/// is thrown away; any other recorder failure keeps the WAV and the note so
/// nothing spoken is lost.
pub fn discard_take(ok: bool, message: &str) -> bool {
    !ok && (message == crate::recorder::silent_recording_message()
        || message == crate::recorder::empty_recording_message())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    Close,
    Stop,
    Ignore,
}

/// Esc (when not arming) or a compositor close request on the Ramble window.
pub fn close_action(recording: bool, stopping: bool) -> CloseAction {
    if stopping {
        CloseAction::Ignore
    } else if recording {
        CloseAction::Stop
    } else {
        CloseAction::Close
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RambleChoice {
    Stop,
    BusyTranscribing,
    Start,
}

pub fn ramble_choice(recording: bool, transcribing: bool) -> RambleChoice {
    if recording {
        RambleChoice::Stop
    } else if transcribing {
        RambleChoice::BusyTranscribing
    } else {
        RambleChoice::Start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn only_a_silent_take_is_discarded() {
        let silent = crate::recorder::silent_recording_message();
        assert!(discard_take(false, silent));
        assert!(!discard_take(
            false,
            "pw-record exited unsuccessfully (exit status: 1)"
        ));
        assert!(!discard_take(true, ""));
    }

    #[test]
    fn close_during_saving_is_ignored() {
        assert_eq!(close_action(false, false), CloseAction::Close);
        assert_eq!(close_action(true, false), CloseAction::Stop);
        assert_eq!(close_action(true, true), CloseAction::Ignore);
        assert_eq!(close_action(false, true), CloseAction::Ignore);
    }

    #[test]
    fn first_esc_arms() {
        let now = Instant::now();
        assert_eq!(ramble_esc(None, now), EscAction::Arm);
    }

    #[test]
    fn second_esc_within_two_seconds_discards() {
        let t0 = Instant::now();
        assert_eq!(
            ramble_esc(Some(t0), t0 + Duration::from_millis(1500)),
            EscAction::Discard
        );
    }

    #[test]
    fn esc_arm_expires_after_two_seconds() {
        let t0 = Instant::now();
        assert_eq!(
            ramble_esc(Some(t0), t0 + Duration::from_millis(2001)),
            EscAction::Arm
        );
    }

    #[test]
    fn recording_stops_even_if_another_bar_is_transcribing() {
        assert_eq!(ramble_choice(true, false), RambleChoice::Stop);
        assert_eq!(ramble_choice(true, true), RambleChoice::Stop);
    }

    #[test]
    fn transcribing_waits() {
        assert_eq!(ramble_choice(false, true), RambleChoice::BusyTranscribing);
    }

    #[test]
    fn idle_starts() {
        assert_eq!(ramble_choice(false, false), RambleChoice::Start);
    }
}
