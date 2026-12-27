//! The one-line key strip at the bottom of each page.

pub const LIBRARY_HINTS: &[(&str, &str)] = &[
    ("Enter", "open"),
    ("Space", "preview"),
    ("Ctrl+N", "new note"),
    ("/", "search"),
];

/// The trash and Transcripts.
pub const LIBRARY_PLACE_HINTS: &[(&str, &str)] = &[
    ("Enter", "open"),
    ("Space", "preview"),
    ("BackSpace", "all notes"),
];

/// Inside the Space preview.
pub const PREVIEW_HINTS: &[(&str, &str)] = &[
    ("Space", "close"),
    ("Enter", "open"),
    ("Arrows", "move"),
    ("PgUp/PgDn", "scroll"),
];

/// `Ctrl+Enter` does the same as `Esc` here, so one of them is enough.
pub const CAPTURE_HINTS: &[(&str, &str)] = &[("Esc", "save and close"), ("Ctrl+F", "find")];

pub const NOTE_HINTS: &[(&str, &str)] = &[
    ("Esc", "library"),
    ("Ctrl+N", "new note"),
    ("Ctrl+F", "find"),
];

/// A note opened from the trash: read-only, and Ctrl+N does nothing.
pub const TRASHED_NOTE_HINTS: &[(&str, &str)] = &[
    ("Esc", "library"),
    ("Ctrl+Shift+R", "restore"),
    ("Ctrl+F", "find"),
];

/// A stored transcript: read-only.
pub const TRANSCRIPT_HINTS: &[(&str, &str)] = &[("Esc", "library"), ("Ctrl+F", "find")];

pub const HELP_HINT: (&str, &str) = ("Ctrl+?", "all keys and options");

use gtk4::prelude::*;
use gtk4::{Align, Box, Label, Orientation, PolicyType, ScrolledWindow};

/// `text` with key names as they are shown on screen.
pub fn display(chord: &str) -> String {
    chord.replace("BackSpace", "\u{232b}")
}

pub fn hint(chord: &str, action: &str) -> Box {
    let item = Box::new(Orientation::Horizontal, 6);
    item.append(
        &Label::builder()
            .label(display(chord))
            .css_classes(["notataka-hint-key"])
            .build(),
    );
    item.append(
        &Label::builder()
            .label(action)
            .css_classes(["notataka-hint"])
            .build(),
    );
    item
}

/// `hints` on the left, clipped at its right end when the strip is too narrow;
/// the help hint on the right, never clipped.
pub fn hint_bar(hints: &[(&str, &str)]) -> Box {
    let left = Box::new(Orientation::Horizontal, 20);
    for (chord, action) in hints {
        left.append(&hint(chord, action));
    }
    let clip = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::External)
        .vscrollbar_policy(PolicyType::Never)
        .hexpand(true)
        .child(&left)
        .build();
    let help = hint(HELP_HINT.0, HELP_HINT.1);
    help.set_halign(Align::End);
    let bar = Box::new(Orientation::Horizontal, 20);
    bar.add_css_class("notataka-hints");
    bar.append(&clip);
    bar.append(&help);
    bar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hint_is_a_real_binding() {
        let all: Vec<&str> = crate::keys::GROUPS
            .iter()
            .flat_map(|(_, b)| b.iter().map(|b| b.keys))
            .collect();
        for (chord, _) in LIBRARY_HINTS
            .iter()
            .chain(LIBRARY_PLACE_HINTS)
            .chain(PREVIEW_HINTS)
            .chain(CAPTURE_HINTS)
            .chain(NOTE_HINTS)
            .chain(TRASHED_NOTE_HINTS)
            .chain(TRANSCRIPT_HINTS)
            .chain([&HELP_HINT])
        {
            assert!(all.contains(chord), "{chord} is not in keys::GROUPS");
        }
    }

    #[test]
    fn backspace_is_drawn_as_a_symbol() {
        assert_eq!(display("Ctrl+Shift+BackSpace"), "Ctrl+Shift+\u{232b}");
        assert_eq!(display("Ctrl+N"), "Ctrl+N");
        assert_eq!(display("BackSpace"), "\u{232b}");
    }
}
