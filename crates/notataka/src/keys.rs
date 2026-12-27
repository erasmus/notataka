//! Every key Notataka binds, in one table. `Super` is only for the entry points
//! `notataka setup` adds; everything inside the app is `Ctrl` or `Ctrl+Shift`.
//! `docs/user.md` carries the same table; `Ctrl+?` shows this one in the app.

use gtk4::gdk::Key;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Label, Orientation};

pub struct Binding {
    pub keys: &'static str,
    pub scope: &'static str,
    pub action: &'static str,
}

const fn b(keys: &'static str, scope: &'static str, action: &'static str) -> Binding {
    Binding {
        keys,
        scope,
        action,
    }
}

pub const GROUPS: &[(&str, &[Binding])] = &[
    (
        "Anywhere",
        &[
            b("Super+N", "desktop", "New capture, or focus the open one"),
            b(
                "Super+R",
                "desktop",
                "Start a ramble, or stop the one recording",
            ),
            b(
                "Super+Shift+Alt+N",
                "desktop",
                "Open or focus Notataka (the Library)",
            ),
            b(
                "Super+Alt+N",
                "desktop",
                "Toggle the open capture window between floating and tiled",
            ),
        ],
    ),
    (
        "Ramble window",
        &[
            b("Enter", "Ramble window", "Stop and keep the take"),
            b("Esc", "Ramble window", "Twice within 2 s: discard the take"),
        ],
    ),
    (
        "Recents panel",
        &[b("Esc", "Recents panel", "Close the panel")],
    ),
    (
        "Writing",
        &[
            b("Ctrl+B / Ctrl+I", "editor", "Bold / italic"),
            b(
                "Ctrl+K",
                "editor",
                "Link: wraps the selection; a URL on the clipboard fills it in",
            ),
            b(
                "Ctrl+Shift+8",
                "editor",
                "Toggle a - list on the selected lines",
            ),
            b(
                "Enter",
                "editor",
                "On a list line: continue the list (an empty item ends it)",
            ),
            b(
                "Tab / Shift+Tab",
                "editor",
                "On a list line: indent / outdent",
            ),
            b(
                "BackSpace",
                "editor",
                "After a list marker: remove the marker",
            ),
            b(
                "Ctrl+F",
                "editor",
                "Find in this note (Enter next, Shift+Enter previous)",
            ),
            b(
                "Ctrl+click",
                "editor",
                "Open a link (plain click when the caret is elsewhere)",
            ),
            b(
                "Ctrl+Shift+L",
                "editor",
                "Clean up the note with your instruction; twice: pick a provider",
            ),
        ],
    ),
    (
        "Capture",
        &[
            b("Ctrl+Enter", "capture", "Save and close"),
            b(
                "Esc",
                "capture",
                "Save and close (an empty note leaves no file)",
            ),
        ],
    ),
    (
        "Both views",
        &[
            b(
                "Ctrl+L",
                "Notataka window",
                "Switch between the Library and the note",
            ),
            b("Ctrl+N", "Notataka window", "New note (in the folder you are in)"),
            b("Ctrl+Shift+F", "Notataka window", "Search in the Library"),
            b(
                "Ctrl+Shift+M",
                "Notataka window",
                "Move the note or selection to a folder, or to a new one",
            ),
            b(
                "Ctrl+Shift+BackSpace",
                "Notataka window",
                "Move to trash (Undo for 5 s)",
            ),
            b(
                "Ctrl+Z",
                "Notataka window",
                "While Undo shows: undo that move, trash or cleanup",
            ),
            b("Ctrl+Shift+P", "Notataka window", "Pin or unpin the note (up to 3)"),
            b("Ctrl+,", "Notataka window", "Preferences"),
            b("Ctrl+?", "Notataka window", "This list"),
        ],
    ),
    (
        "Library",
        &[
            b("Enter", "Library", "Open the note or folder"),
            b(
                "Space",
                "Library",
                "Preview the note under the pointer or the focused one; on the Older notes line, unfold or fold it",
            ),
            b("/", "Library", "Focus search"),
            b(
                "Arrows",
                "Library",
                "Move between tiles and folders, also with the preview open; Shift extends the selection",
            ),
            b(
                "Home / End",
                "Library",
                "First / last note",
            ),
            b(
                "PgUp/PgDn",
                "Library",
                "Move a page of tiles; with the preview open, scroll it",
            ),
            b("Ctrl+A", "Library", "Select every tile"),
            b(
                "Ctrl+Space",
                "Library",
                "Add the focused tile to the selection, or take it out",
            ),

            b(
                "Delete",
                "Library",
                "Move the selected notes to trash (Undo for 5 s)",
            ),
            b(
                "BackSpace",
                "Library",
                "Show all notes again",
            ),
            b(
                "Esc",
                "Library",
                "Close the preview, clear the selection, then the search, then show all notes",
            ),
        ],
    ),
    (
        "Note view",
        &[
            b(
                "Esc",
                "Note view",
                "Save and go back to the Library (closes find first)",
            ),
            b("Ctrl+P", "Note view", "Open the next pinned note"),
            b(
                "Ctrl+Shift+R",
                "Trash",
                "Restore the open note",
            ),
            b(
                "Ctrl+Shift+BackSpace",
                "Trash",
                "Twice within 2 s: delete the open note forever",
            ),
        ],
    ),
];

pub fn is_help_key(key: Key, state: gtk4::gdk::ModifierType) -> bool {
    state.contains(gtk4::gdk::ModifierType::CONTROL_MASK) && key == Key::question
}

/// A small window listing [`GROUPS`]. Esc or `Ctrl+?` closes it.
pub fn show(parent: &impl IsA<gtk4::Window>) {
    let window = gtk4::Window::builder()
        .title("Notataka Keys")
        .transient_for(parent)
        .modal(true)
        .default_width(560)
        .default_height(620)
        .css_classes(["notataka", "notataka-keys"])
        .build();
    let col = gtk4::Box::new(Orientation::Vertical, 2);
    col.set_margin_top(18);
    col.set_margin_bottom(18);
    col.set_margin_start(22);
    col.set_margin_end(22);
    for (title, bindings) in GROUPS {
        col.append(
            &Label::builder()
                .label(title.to_uppercase())
                .halign(Align::Start)
                .css_classes(["notataka-group"])
                .margin_top(12)
                .margin_bottom(4)
                .build(),
        );
        let grid = gtk4::Grid::builder()
            .column_spacing(16)
            .row_spacing(6)
            .build();
        for (row, binding) in bindings.iter().enumerate() {
            let keys = Label::builder()
                .label(crate::hint_bar::display(binding.keys))
                .halign(Align::Start)
                .valign(Align::Start)
                .css_classes(["notataka-kbd"])
                .build();
            let action = Label::builder()
                .label(binding.action)
                .halign(Align::Start)
                .xalign(0.0)
                .wrap(true)
                .hexpand(true)
                .build();
            let scope = Label::builder()
                .label(binding.scope)
                .halign(Align::End)
                .valign(Align::Start)
                .css_classes(["notataka-meta"])
                .build();
            grid.attach(&keys, 0, row as i32, 1, 1);
            grid.attach(&action, 1, row as i32, 1, 1);
            grid.attach(&scope, 2, row as i32, 1, 1);
        }
        col.append(&grid);
    }
    col.append(
        &Label::builder()
            .label("Options: Ctrl+, opens Preferences")
            .halign(Align::Start)
            .css_classes(["notataka-meta"])
            .margin_top(16)
            .build(),
    );
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&col)
        .build();
    window.set_child(Some(&scroll));
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed({
        let window = window.downgrade();
        move |_, key, _, state| {
            if key == Key::Escape || is_help_key(key, state) {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    });
    window.add_controller(keys);
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn super_is_only_for_desktop_entry_points() {
        for (_, bindings) in GROUPS {
            for binding in *bindings {
                assert_eq!(
                    binding.keys.contains("Super"),
                    binding.scope == "desktop",
                    "{}",
                    binding.keys
                );
            }
        }
    }

    #[test]
    fn no_chord_is_bound_twice_in_one_place() {
        // The same key may mean different things in different places (Esc,
        // Enter), never two things in one.
        let mut seen = HashSet::new();
        for (_, bindings) in GROUPS {
            for binding in *bindings {
                assert!(
                    seen.insert((binding.keys, binding.scope)),
                    "{} twice in {}",
                    binding.keys,
                    binding.scope
                );
            }
        }
    }

    /// The Keys section of `docs/user.md`, lowercased, without backticks.
    fn docs_keys_section() -> String {
        let docs = include_str!("../../../docs/user.md");
        let start = docs.find("\n## Keys\n").expect("a Keys section");
        let rest = &docs[start + 1..];
        let end = rest[3..].find("\n## ").map_or(rest.len(), |i| i + 3);
        rest[..end].replace('`', "").to_lowercase()
    }

    /// This list and the docs table drifted apart once. Every chord
    /// here must be in the docs, and every place name too.
    #[test]
    fn every_chord_and_place_is_in_the_user_docs() {
        let docs = docs_keys_section();
        for (_, bindings) in GROUPS {
            for binding in *bindings {
                for chord in binding.keys.split(" / ") {
                    let chord = chord.to_lowercase();
                    assert!(
                        docs.contains(&format!("| {chord}"))
                            || docs.contains(&format!(" {chord} |"))
                            || docs.contains(&format!(" {chord},"))
                            || docs.contains(&format!("{chord} / "))
                            || docs.contains(&format!("/ {chord}")),
                        "{} is not in the Keys table of docs/user.md",
                        binding.keys
                    );
                }
                let place = match binding.scope {
                    "desktop" => "anywhere",
                    other => other,
                };
                assert!(
                    docs.contains(&format!("| {} |", place.to_lowercase()))
                        || docs.contains(&format!("| {}, ", place.to_lowercase()))
                        || docs.contains(&format!(", {} |", place.to_lowercase())),
                    "the place {place:?} is not in the Keys table of docs/user.md"
                );
            }
        }
    }

    /// And the other way: every row of the docs table is in this list.
    #[test]
    fn every_docs_row_has_a_binding() {
        let listed: Vec<String> = GROUPS
            .iter()
            .flat_map(|(_, b)| b.iter())
            .flat_map(|b| b.keys.split(" / "))
            .map(|k| k.to_lowercase())
            .collect();
        for line in docs_keys_section().lines().filter(|l| l.starts_with("| ")) {
            let cell = line.trim_start_matches("| ").split(" |").next().unwrap();
            if cell == "key" || cell.starts_with("---") {
                continue;
            }
            // The first chord of the cell stands for the row.
            let first = cell
                .split([',', '/'])
                .next()
                .unwrap()
                .trim()
                .trim_end_matches(" on a list line")
                .trim_end_matches(" after a list marker");
            assert!(
                listed.iter().any(|k| k == first || k.starts_with(first)),
                "docs row {cell:?} has no entry in keys::GROUPS"
            );
        }
    }

    #[test]
    fn the_audited_chords_are_listed() {
        let all: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, b)| b.iter().map(|b| b.keys))
            .collect();
        for chord in ["Ctrl+K", "Ctrl+Shift+F", "Ctrl+P", "Ctrl+L", "Ctrl+?"] {
            assert!(all.contains(&chord), "{chord} missing");
        }
        for gone in [
            "Ctrl+/",
            "Ctrl+0 … Ctrl+9",
            "Ctrl+Shift+K",
            "Ctrl+\\",
            "Ctrl+Shift+E",
        ] {
            assert!(!all.contains(&gone), "{gone} should be unbound");
        }
    }

    #[test]
    fn esc_leaves_the_note() {
        let (_, note) = GROUPS.iter().find(|(t, _)| *t == "Note view").unwrap();
        assert!(note.iter().any(|b| b.keys == "Esc"));
        assert_eq!(crate::hint_bar::NOTE_HINTS[0], ("Esc", "library"));
    }

    #[test]
    fn help_is_ctrl_question_mark_only() {
        use gtk4::gdk::ModifierType;
        let ctrl = ModifierType::CONTROL_MASK;
        assert!(is_help_key(Key::question, ctrl | ModifierType::SHIFT_MASK));
        assert!(is_help_key(Key::question, ctrl));
        assert!(!is_help_key(Key::slash, ctrl));
        assert!(!is_help_key(Key::KP_Divide, ctrl));
        assert!(!is_help_key(Key::question, ModifierType::SHIFT_MASK));
    }
}
