//! How the Library lays notes out: how much text a tile shows, which notes
//! fold away, and when the selection bar shows. No GTK.

use std::time::{Duration, SystemTime};

use crate::note::Note;

/// How much of a note its Library tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Four,
    Two,
    One,
    /// Title and date only: notes older than `OLDER_DAYS`.
    TitleOnly,
}

impl Tier {
    /// Lines of body text.
    pub fn lines(self) -> i32 {
        match self {
            Tier::Four => 4,
            Tier::Two => 2,
            Tier::One => 1,
            Tier::TitleOnly => 0,
        }
    }
}

/// Notes last edited longer ago than this fold away in the Library.
pub const OLDER_DAYS: u64 = 30;

/// This many notes always show. Folding is there to keep the Library from
/// getting crowded, so a small one never folds.
pub const ALWAYS_SHOWN: usize = 16;

pub const TRASH_KEPT_MESSAGE: &str = "Kept for 30 days, then removed";

/// The tier of the tile at `position` in a grid `columns` wide: the first two
/// rows show four lines, the next two show two, later rows one. Tiles in a
/// row always share a tier. `columns` 0 is treated as 1.
pub fn tier_for(position: usize, columns: usize) -> Tier {
    match position / columns.max(1) {
        0 | 1 => Tier::Four,
        2 | 3 => Tier::Two,
        _ => Tier::One,
    }
}

/// An arrow key in the Library grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

/// Where `step` lands from position `at` in a grid of `len` notes, `columns`
/// wide. `Down` into a short last row lands on its last note. `None` when
/// there is nothing that way.
fn grid_step(at: usize, len: usize, columns: usize, step: Step) -> Option<usize> {
    if at >= len {
        return None;
    }
    let columns = columns.max(1);
    match step {
        Step::Left => at.checked_sub(1),
        Step::Right => Some(at + 1).filter(|next| *next < len),
        Step::Up => at.checked_sub(columns),
        Step::Down => {
            let last = len - 1;
            (at / columns < last / columns).then(|| (at + columns).min(last))
        }
    }
}

/// Which cells of the Library grid hold what. The "Older notes" line is a
/// row of the grid between the recent and the older notes:
///
/// ```text
/// recent  recent  recent
/// recent  (pad)   (pad)
/// line    (rest)  (rest)
/// older   older   older
/// ```
///
/// The line is drawn across its whole row from the first cell. Pads and rest
/// are empty cells, there only to end the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridLayout {
    recent: usize,
    /// Older notes shown; none while the fold is closed.
    older: usize,
    /// Cells between the recent and the older notes: 0 without a line.
    band: usize,
    columns: usize,
}

/// Where an arrow key lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    Note(usize),
    Fold,
}

impl GridLayout {
    /// `older` counts the older notes shown, so it is 0 while the fold is
    /// closed; `fold` is whether there is a line at all.
    pub fn new(recent: usize, older: usize, fold: bool, columns: usize) -> Self {
        let columns = columns.max(1);
        let pad = (columns - recent % columns) % columns;
        let band = match (fold, older) {
            (false, _) => 0,
            // Nothing comes after a closed line, so its row need not be full.
            (true, 0) => pad + 1,
            (true, _) => pad + columns,
        };
        GridLayout {
            recent,
            older,
            band,
            columns,
        }
    }

    /// The cells that are not notes: the line and the empty cells around it.
    pub fn band(&self) -> std::ops::Range<usize> {
        self.recent..self.recent + self.band
    }

    /// The cell of the "Older notes" line.
    pub fn fold_at(&self) -> Option<usize> {
        (self.band > 0).then(|| self.recent.next_multiple_of(self.columns))
    }

    /// The first note, `None` when no notes are shown.
    pub fn first_note(&self) -> Option<usize> {
        self.nearest_note(0)
    }

    pub fn last_note(&self) -> Option<usize> {
        self.nearest_note(usize::MAX)
    }

    /// The first older note, when the fold is open.
    pub fn first_older(&self) -> Option<usize> {
        (self.older > 0).then_some(self.band().end)
    }

    /// `at` when it is a note, else a note close to it.
    pub fn nearest_note(&self, at: usize) -> Option<usize> {
        let last = (self.recent + self.older).checked_sub(1)?;
        Some(if at < self.recent {
            at
        } else if self.older == 0 || at < self.band().end {
            // The last recent note, or the first older one without any.
            self.recent.checked_sub(1).unwrap_or(self.band().end)
        } else {
            at.min(last + self.band)
        })
    }

    /// The note `step` leads to from the note at `at`, passing over the line.
    pub fn step(&self, at: usize, step: Step) -> Option<usize> {
        let older_from = self.band().end;
        if at < self.recent {
            let within = grid_step(at, self.recent, self.columns, step);
            return within.or_else(|| match step {
                Step::Right => self.first_older(),
                Step::Down => self.below_fold(self.column(at)),
                Step::Left | Step::Up => None,
            });
        }
        let at = at.checked_sub(older_from)?;
        let within = grid_step(at, self.older, self.columns, step);
        within.map(|to| to + older_from).or_else(|| match step {
            Step::Left => self.recent.checked_sub(1),
            Step::Up => self.above_fold(at),
            Step::Right | Step::Down => None,
        })
    }

    /// The column of the note at `at`.
    pub fn column(&self, at: usize) -> usize {
        at % self.columns
    }

    /// The note above the line in `column`, or the last one when its row is
    /// shorter.
    pub fn above_fold(&self, column: usize) -> Option<usize> {
        let last = self.recent.checked_sub(1)?;
        Some((last / self.columns * self.columns + column).min(last))
    }

    /// The note below the open line in `column`, or the last of a short row.
    pub fn below_fold(&self, column: usize) -> Option<usize> {
        let first = self.first_older()?;
        Some(first + column.min(self.older - 1).min(self.columns - 1))
    }

    /// Where a plain arrow key lands from the note at `at`: as `step`, but
    /// `Up` and `Down` stop at the line on their way past it.
    pub fn arrow(&self, at: usize, step: Step) -> Option<Landing> {
        let to = self.step(at, step);
        let was_recent = at < self.recent;
        let stays = to.is_some_and(|to| (to < self.recent) == was_recent);
        let at_line = match step {
            Step::Down => was_recent,
            Step::Up => !was_recent,
            Step::Left | Step::Right => false,
        };
        if self.band > 0 && at_line && !stays {
            return Some(Landing::Fold);
        }
        to.map(Landing::Note)
    }
}

/// Index of the first note last edited more than `OLDER_DAYS` before `now`;
/// `notes.len()` when there is none. `notes` is newest first.
fn older_start(notes: &[Note], now: SystemTime) -> usize {
    let limit = Duration::from_secs(OLDER_DAYS * 24 * 3600);
    notes
        .iter()
        .position(|n| now.duration_since(n.modified).is_ok_and(|age| age > limit))
        .unwrap_or(notes.len())
}

/// Index of the first note that folds away: older than `OLDER_DAYS` and not
/// among the first `ALWAYS_SHOWN`. `notes.len()` when none does.
pub fn fold_start(notes: &[Note], now: SystemTime) -> usize {
    older_start(notes, now).max(ALWAYS_SHOWN).min(notes.len())
}

/// The selection bar shows for two or more notes, or for one picked on
/// purpose. Arrow keys select the tile they land on; that alone is not it.
pub fn selection_bar_shown(selected: usize, deliberate: bool) -> bool {
    selected >= 2 || (selected == 1 && deliberate)
}

pub fn match_count_message(count: usize, query: &str) -> String {
    let query = query.trim();
    if count == 1 {
        format!("1 note matches \u{201c}{query}\u{201d}")
    } else {
        format!("{count} notes match \u{201c}{query}\u{201d}")
    }
}

/// The count beside "Older notes".
pub fn older_fold_message(count: usize) -> String {
    if count == 1 {
        "1 note".to_string()
    } else {
        format!("{count} notes")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn note_aged(days: u64, now: SystemTime) -> Note {
        Note {
            path: PathBuf::from(format!("/v/{days}.md")),
            title: format!("{days} days"),
            modified: now - Duration::from_secs(days * 24 * 3600),
            raw: false,
            snippet: String::new(),
            preview: String::new(),
            folder: None,
        }
    }

    #[test]
    fn tiers_follow_rows_at_three_columns() {
        for p in 0..6 {
            assert_eq!(tier_for(p, 3), Tier::Four, "position {p}");
        }
        for p in 6..12 {
            assert_eq!(tier_for(p, 3), Tier::Two, "position {p}");
        }
        assert_eq!(tier_for(12, 3), Tier::One);
        assert_eq!(tier_for(500, 3), Tier::One);
    }

    #[test]
    fn one_column_tiers_are_two_notes_each() {
        assert_eq!(tier_for(1, 1), Tier::Four);
        assert_eq!(tier_for(2, 1), Tier::Two);
        assert_eq!(tier_for(3, 1), Tier::Two);
        assert_eq!(tier_for(4, 1), Tier::One);
    }

    #[test]
    fn zero_columns_count_as_one() {
        for p in 0..8 {
            assert_eq!(tier_for(p, 0), tier_for(p, 1));
        }
    }

    #[test]
    fn arrows_step_through_the_grid() {
        // 0 1 2 / 3 4 5 / 6
        let step = |at, step| grid_step(at, 7, 3, step);
        assert_eq!(step(1, Step::Right), Some(2));
        assert_eq!(step(2, Step::Right), Some(3));
        assert_eq!(step(6, Step::Right), None);
        assert_eq!(step(3, Step::Left), Some(2));
        assert_eq!(step(0, Step::Left), None);
        assert_eq!(step(4, Step::Up), Some(1));
        assert_eq!(step(1, Step::Up), None);
        assert_eq!(step(1, Step::Down), Some(4));
        assert_eq!(step(5, Step::Down), Some(6));
        assert_eq!(step(6, Step::Down), None);
        assert_eq!(step(7, Step::Up), None);
        assert_eq!(grid_step(0, 0, 0, Step::Down), None);
    }

    #[test]
    fn the_line_starts_a_row_under_the_last_recent_note() {
        // Closed: 4 recent notes at 3 columns, two pads, then the line.
        let closed = GridLayout::new(4, 0, true, 3);
        assert_eq!(closed.band(), 4..7);
        assert_eq!(closed.fold_at(), Some(6));
        assert_eq!(closed.last_note(), Some(3));
        // Open: the line has its row to itself and older notes start the next.
        let open = GridLayout::new(4, 5, true, 3);
        assert_eq!(open.band(), 4..9);
        assert_eq!(open.fold_at(), Some(6));
        assert_eq!(open.first_older(), Some(9));
        assert_eq!(open.last_note(), Some(13));
        // A full last row needs no pads.
        assert_eq!(GridLayout::new(6, 0, true, 3).band(), 6..7);
        // Nothing recent: the line comes first.
        let old = GridLayout::new(0, 2, true, 3);
        assert_eq!(old.fold_at(), Some(0));
        assert_eq!(old.first_note(), Some(3));
        // One column, and zero columns counting as one.
        assert_eq!(GridLayout::new(2, 2, true, 1).band(), 2..3);
        assert_eq!(
            GridLayout::new(2, 2, true, 0),
            GridLayout::new(2, 2, true, 1)
        );
    }

    #[test]
    fn older_notes_start_a_row_whatever_the_columns() {
        for columns in 1..=12 {
            for recent in 0..30 {
                let l = GridLayout::new(recent, 3, true, columns);
                assert_eq!(l.first_older().unwrap() % columns, 0);
                assert_eq!(l.fold_at().unwrap() % columns, 0);
                assert!(l.band().contains(&l.fold_at().unwrap()));
                let closed = GridLayout::new(recent, 0, true, columns);
                assert_eq!(closed.fold_at(), l.fold_at());
                assert_eq!(closed.band().end, l.fold_at().unwrap() + 1);
            }
        }
    }

    #[test]
    fn a_grid_without_a_line_is_only_notes() {
        let l = GridLayout::new(4, 0, false, 3);
        assert!(l.band().is_empty());
        assert_eq!(l.fold_at(), None);
        assert_eq!(l.last_note(), Some(3));
        assert_eq!(l.arrow(3, Step::Down), None);
        assert_eq!(l.arrow(1, Step::Down), Some(Landing::Note(3)));
        let none = GridLayout::new(0, 0, false, 3);
        assert_eq!(none.first_note(), None);
        assert_eq!(none.last_note(), None);
    }

    #[test]
    fn nearest_note_leaves_the_line() {
        let l = GridLayout::new(4, 5, true, 3);
        assert_eq!(l.nearest_note(2), Some(2));
        assert_eq!(l.nearest_note(6), Some(3));
        assert_eq!(l.nearest_note(10), Some(10));
        assert_eq!(l.nearest_note(99), Some(13));
    }

    #[test]
    fn steps_pass_over_the_line() {
        // 0 1 2 / 3 . . / line / 9 10 11 / 12 13
        let l = GridLayout::new(4, 5, true, 3);
        assert_eq!(l.step(1, Step::Down), Some(3));
        assert_eq!(l.step(3, Step::Right), Some(9));
        assert_eq!(l.step(3, Step::Down), Some(9));
        assert_eq!(l.step(9, Step::Left), Some(3));
        assert_eq!(l.step(11, Step::Up), Some(3));
        assert_eq!(l.step(11, Step::Down), Some(13));
        assert_eq!(l.step(13, Step::Right), None);
        assert_eq!(l.step(0, Step::Up), None);
        // The column is kept, as far as the short row allows.
        let l = GridLayout::new(3, 2, true, 3);
        assert_eq!(l.step(2, Step::Down), Some(7));
        assert_eq!(l.step(7, Step::Up), Some(1));
        // Closed, there is nothing past the line.
        let closed = GridLayout::new(4, 0, true, 3);
        assert_eq!(closed.step(3, Step::Right), None);
        assert_eq!(closed.step(3, Step::Down), None);
    }

    #[test]
    fn up_and_down_stop_at_the_line() {
        let open = GridLayout::new(4, 5, true, 3);
        assert_eq!(open.arrow(1, Step::Down), Some(Landing::Note(3)));
        assert_eq!(open.arrow(3, Step::Down), Some(Landing::Fold));
        assert_eq!(open.arrow(3, Step::Right), Some(Landing::Note(9)));
        assert_eq!(open.arrow(10, Step::Up), Some(Landing::Fold));
        assert_eq!(open.arrow(12, Step::Up), Some(Landing::Note(9)));
        assert_eq!(open.arrow(13, Step::Down), None);
        let closed = GridLayout::new(4, 0, true, 3);
        assert_eq!(closed.arrow(3, Step::Down), Some(Landing::Fold));
        assert_eq!(closed.arrow(3, Step::Right), None);
        let old = GridLayout::new(0, 2, true, 3);
        assert_eq!(old.arrow(3, Step::Up), Some(Landing::Fold));
    }

    #[test]
    fn tier_lines() {
        assert_eq!(Tier::Four.lines(), 4);
        assert_eq!(Tier::Two.lines(), 2);
        assert_eq!(Tier::One.lines(), 1);
        assert_eq!(Tier::TitleOnly.lines(), 0);
    }

    #[test]
    fn older_start_is_the_first_note_past_thirty_days() {
        let now = SystemTime::now();
        let notes = [note_aged(1, now), note_aged(29, now), note_aged(31, now)];
        assert_eq!(older_start(&notes, now), 2);
        assert_eq!(older_start(&notes[..2], now), 2);
        assert_eq!(older_start(&[], now), 0);
        assert_eq!(older_start(&notes[2..], now), 0);
    }

    #[test]
    fn a_note_from_the_future_is_recent() {
        let now = SystemTime::now();
        let mut n = note_aged(0, now);
        n.modified = now + Duration::from_secs(3600);
        assert_eq!(older_start(&[n], now), 1);
    }

    #[test]
    fn nothing_folds_up_to_sixteen_notes() {
        let now = SystemTime::now();
        let old: Vec<Note> = (0..17).map(|i| note_aged(40 + i, now)).collect();
        assert_eq!(fold_start(&[], now), 0);
        assert_eq!(fold_start(&old[..3], now), 3);
        assert_eq!(fold_start(&old[..16], now), 16);
        // The seventeenth folds; the sixteen newest stay.
        assert_eq!(fold_start(&old, now), 16);
    }

    #[test]
    fn past_sixteen_only_notes_over_thirty_days_fold() {
        let now = SystemTime::now();
        let mut notes: Vec<Note> = (0..20).map(|_| note_aged(5, now)).collect();
        assert_eq!(fold_start(&notes, now), 20);
        notes.extend((0..4).map(|i| note_aged(40 + i, now)));
        assert_eq!(fold_start(&notes, now), 20);
        // Few recent notes: older ones fill up to sixteen.
        assert_eq!(fold_start(&notes[15..], now), 9);
        let few: Vec<Note> = (0..30).map(|i| note_aged(20 + i * 5, now)).collect();
        assert_eq!(fold_start(&few, now), 16);
    }

    #[test]
    fn leaving_the_line_keeps_the_column() {
        // 0 1 2 / 3 4 . / line / 9 10 11 / 12 13
        let l = GridLayout::new(5, 5, true, 3);
        assert_eq!(l.column(4), 1);
        assert_eq!(l.above_fold(1), Some(4));
        assert_eq!(l.above_fold(2), Some(4));
        assert_eq!(l.below_fold(2), Some(11));
        // A column from before the window got narrower.
        assert_eq!(l.below_fold(7), Some(11));
        assert_eq!(GridLayout::new(5, 0, true, 3).below_fold(1), None);
        assert_eq!(GridLayout::new(3, 1, true, 3).below_fold(2), Some(6));
    }

    #[test]
    fn selection_bar_needs_two_notes_or_a_deliberate_one() {
        assert!(selection_bar_shown(2, false));
        assert!(selection_bar_shown(1, true));
        assert!(!selection_bar_shown(1, false));
        assert!(!selection_bar_shown(0, true));
    }

    #[test]
    fn messages() {
        assert_eq!(
            match_count_message(1, "budget"),
            "1 note matches \u{201c}budget\u{201d}"
        );
        assert_eq!(
            match_count_message(3, " budget "),
            "3 notes match \u{201c}budget\u{201d}"
        );
        assert_eq!(older_fold_message(1), "1 note");
        assert_eq!(older_fold_message(41), "41 notes");
    }
}
