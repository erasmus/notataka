#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveStatus {
    Hidden,
    Saving,
    Saved,
    Error,
}

/// How the save control draws. Saving is the pixel loader; every settled state is the floppy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveGlyph {
    Idle,
    Loader,
    Saved,
    Error,
}

pub const SAVE_ICON: &str = crate::icons::SAVED;

/// The loader is five square pixels on a circle, drawn in the floppy's 16px box.
pub const LOADER_BOX: i32 = 16;
pub const LOADER_CELL: i32 = 3;
/// One step of the stepped animation.
pub const LOADER_STEP_MS: u64 = 200;

/// Top-left of each square, clockwise from 12 o'clock.
const RING: [(i32, i32); 5] = [(6, 0), (12, 4), (10, 11), (2, 11), (0, 4)];
const TAIL: [f64; 3] = [1.0, 0.55, 0.28];
/// Unlit squares stay faintly visible so the ring keeps its shape.
pub const LOADER_UNLIT: f64 = 0.14;

/// `(x, y, alpha)` of each square at animation `frame`: a lit head walks the
/// ring clockwise with a two-square fading tail.
pub fn loader_cells(frame: usize) -> [(i32, i32, f64); 5] {
    let head = frame % RING.len();
    let mut out = [(0, 0, LOADER_UNLIT); 5];
    for (i, &(x, y)) in RING.iter().enumerate() {
        let behind = (head + RING.len() - i) % RING.len();
        out[i] = (x, y, TAIL.get(behind).copied().unwrap_or(LOADER_UNLIT));
    }
    out
}

pub fn save_glyph(status: SaveStatus) -> SaveGlyph {
    match status {
        SaveStatus::Hidden => SaveGlyph::Idle,
        SaveStatus::Saving => SaveGlyph::Loader,
        SaveStatus::Saved => SaveGlyph::Saved,
        SaveStatus::Error => SaveGlyph::Error,
    }
}

pub fn save_tooltip(status: SaveStatus) -> &'static str {
    match status {
        SaveStatus::Hidden => "Nothing to save yet",
        SaveStatus::Saving => "Saving\u{2026}",
        SaveStatus::Saved => "Saved",
        SaveStatus::Error => "Save failed",
    }
}

pub fn after_load(on_disk: bool) -> SaveStatus {
    if on_disk {
        SaveStatus::Saved
    } else {
        SaveStatus::Hidden
    }
}

pub fn after_edit(has_content: bool) -> SaveStatus {
    if has_content {
        SaveStatus::Saving
    } else {
        SaveStatus::Hidden
    }
}

pub fn after_write(success: bool) -> SaveStatus {
    if success {
        SaveStatus::Saved
    } else {
        SaveStatus::Error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_content_marks_saving() {
        assert_eq!(after_edit(true), SaveStatus::Saving);
    }

    #[test]
    fn empty_buffer_hides_the_mark() {
        assert_eq!(after_edit(false), SaveStatus::Hidden);
        assert_eq!(save_glyph(SaveStatus::Hidden), SaveGlyph::Idle);
    }

    #[test]
    fn successful_write_marks_saved() {
        assert_eq!(after_write(true), SaveStatus::Saved);
        assert_eq!(save_glyph(SaveStatus::Saved), SaveGlyph::Saved);
    }

    #[test]
    fn failed_write_marks_error() {
        assert_eq!(after_write(false), SaveStatus::Error);
        assert_eq!(save_glyph(SaveStatus::Error), SaveGlyph::Error);
    }

    #[test]
    fn after_error_the_next_edit_retries_as_saving() {
        assert_eq!(after_write(false), SaveStatus::Error);
        assert_eq!(after_edit(true), SaveStatus::Saving);
        assert_eq!(after_write(true), SaveStatus::Saved);
    }

    #[test]
    fn opening_an_on_disk_note_marks_saved() {
        assert_eq!(after_load(true), SaveStatus::Saved);
    }

    #[test]
    fn opening_an_unsaved_note_hides_the_mark() {
        assert_eq!(after_load(false), SaveStatus::Hidden);
    }

    #[test]
    fn saving_is_the_loader_and_saved_is_the_floppy() {
        assert_eq!(save_glyph(SaveStatus::Saving), SaveGlyph::Loader);
        assert_eq!(save_tooltip(SaveStatus::Saving), "Saving\u{2026}");
        assert_eq!(save_glyph(SaveStatus::Saved), SaveGlyph::Saved);
        assert_eq!(save_tooltip(SaveStatus::Saved), "Saved");
        assert_ne!(
            save_glyph(SaveStatus::Saving),
            save_glyph(SaveStatus::Saved)
        );
    }

    #[test]
    fn error_stays_a_floppy_and_an_empty_note_is_idle() {
        assert_eq!(save_glyph(SaveStatus::Error), SaveGlyph::Error);
        assert_eq!(save_tooltip(SaveStatus::Error), "Save failed");
        assert_eq!(save_glyph(SaveStatus::Hidden), SaveGlyph::Idle);
        assert_eq!(save_tooltip(SaveStatus::Hidden), "Nothing to save yet");
    }

    #[test]
    fn five_squares_fit_the_box_and_mirror_left_to_right() {
        let cells = loader_cells(0);
        assert_eq!(cells.len(), 5);
        for (x, y, _) in cells {
            assert!(x >= 0 && y >= 0);
            assert!(x + LOADER_CELL <= LOADER_BOX && y + LOADER_CELL <= LOADER_BOX);
        }
        // Clockwise from 12 o'clock: 1 mirrors 4, 2 mirrors 3, about the top square's centre.
        let axis2 = 2 * cells[0].0 + LOADER_CELL;
        assert_eq!(cells[1].0 + cells[4].0 + LOADER_CELL, axis2);
        assert_eq!(cells[2].0 + cells[3].0 + LOADER_CELL, axis2);
        assert_eq!(cells[1].1, cells[4].1);
        assert_eq!(cells[2].1, cells[3].1);
    }

    #[test]
    fn one_head_walks_clockwise_with_a_fading_tail_and_period_five() {
        let alphas = |frame| loader_cells(frame).map(|c| c.2);
        assert_eq!(alphas(0), [1.0, LOADER_UNLIT, LOADER_UNLIT, 0.28, 0.55]);
        assert_eq!(alphas(1), [0.55, 1.0, LOADER_UNLIT, LOADER_UNLIT, 0.28]);
        assert_eq!(alphas(5), alphas(0));
        for frame in 0..5 {
            assert_eq!(alphas(frame).iter().filter(|a| **a == 1.0).count(), 1);
        }
    }
}
