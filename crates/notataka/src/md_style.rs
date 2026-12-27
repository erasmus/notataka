use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::glib;
use gtk4::pango::{Style as PangoStyle, Underline};
use gtk4::prelude::*;
use gtk4::{TextBuffer, TextTag, TextView};
use notataka_core::{
    byte_to_char, char_to_byte, editor_side_margin, heading_pixels_above, heading_scale,
    headline_span, snap_caret, style_spans, CharIndex, StyleKind, ThemeColors,
    EDITOR_BOTTOM_MARGIN, EDITOR_LINE_PAD, EDITOR_MIN_GUTTER, EDITOR_TOP_MARGIN,
};

const HIDDEN: &str = "md-marker-hidden";
const MARKER: &str = "md-marker";
const FOLDED: &str = "md-fold-hidden";
const FOLD_BUTTON: i32 = 24;

/// Per-editor transcript fold: starts folded for every note; the
/// chevron in the left gutter toggles it; a find hit inside opens it.
struct Fold {
    folded: Cell<bool>,
    button: gtk4::Button,
    /// What the buffer is tagged with now; `None` once its text changed.
    applied: RefCell<Option<Vec<Tagged>>>,
    /// The text is a note without its title, so its first line is not a
    /// headline and an empty one is not a new note.
    body_only: Cell<bool>,
}

/// A tag's name and the characters it covers.
type Tagged = (&'static str, i32, i32);

thread_local! {
    static FOLDS: RefCell<Vec<(glib::WeakRef<TextView>, Rc<Fold>)>> =
        const { RefCell::new(Vec::new()) };
}

fn fold_for(view: &TextView) -> Option<Rc<Fold>> {
    FOLDS.with(|f| {
        let mut f = f.borrow_mut();
        f.retain(|(w, _)| w.upgrade().is_some());
        f.iter()
            .find(|(w, _)| w.upgrade().as_ref() == Some(view))
            .map(|(_, fold)| fold.clone())
    })
}

/// A newly opened note starts with its transcript folded.
pub fn reset_fold(view: &TextView) {
    if let Some(fold) = fold_for(view) {
        fold.folded.set(true);
        apply_to(view);
    }
}

fn install_fold(view: &TextView) {
    let button = gtk4::Button::builder()
        .icon_name(crate::icons::CARET_RIGHT)
        .has_frame(false)
        .focus_on_click(false)
        .can_focus(false)
        .width_request(FOLD_BUTTON)
        .height_request(FOLD_BUTTON)
        .css_classes(["notataka-fold"])
        .visible(false)
        .build();
    view.add_overlay(&button, 0, 0);
    let fold = Rc::new(Fold {
        folded: Cell::new(true),
        button: button.clone(),
        applied: RefCell::new(None),
        body_only: Cell::new(false),
    });
    FOLDS.with(|f| f.borrow_mut().push((view.downgrade(), fold)));
    let view = view.downgrade();
    button.connect_clicked(move |_| {
        let Some(view) = view.upgrade() else {
            return;
        };
        let Some(fold) = fold_for(&view) else {
            return;
        };
        let folding = !fold.folded.get();
        fold.folded.set(folding);
        if folding {
            park_caret_above_fold(&view);
        }
        apply_to(&view);
    });
}

/// With the transcript folded, a caret inside the hidden text goes to the
/// end of the `## Transcript` line (a click below a short note lands there).
/// Returns whether it moved.
fn park_caret_above_fold(view: &TextView) -> bool {
    let buffer = view.buffer();
    if buffer.has_selection() {
        return false;
    }
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    let Some(f) = notataka_core::transcript_fold(&text) else {
        return false;
    };
    let caret = char_to_byte(&text, buffer.cursor_position().max(0) as usize);
    if caret < f.body_start {
        return false;
    }
    let heading_end = byte_to_char(&text, f.body_start.saturating_sub(1));
    buffer.place_cursor(&buffer.iter_at_offset(heading_end as i32));
    true
}

/// The transcript's hidden part, when it is folded. Sets the chevron too.
fn update_fold(view: &TextView, fold: &Fold, text: &str) -> Option<(usize, usize)> {
    let buffer = view.buffer();
    let Some(f) = notataka_core::transcript_fold(text) else {
        fold.button.set_visible(false);
        return None;
    };
    // A selection reaching into the transcript (a find hit) opens the fold.
    if let Some((_, b)) = buffer.selection_bounds() {
        if char_to_byte(text, b.offset() as usize) > f.body_start {
            fold.folded.set(false);
        }
    }
    let folded = fold.folded.get();
    fold.button.set_icon_name(if folded {
        crate::icons::CARET_RIGHT
    } else {
        crate::icons::CARET_DOWN
    });
    let verb = if folded { "Show" } else { "Hide" };
    fold.button
        .set_tooltip_text(Some(&format!("{verb} {}", f.label.to_lowercase())));
    fold.button.set_visible(true);
    folded.then_some((f.body_start, f.end))
}

fn position_fold_button(view: &TextView, text: &str, heading: usize) {
    let Some(fold) = fold_for(view) else {
        return;
    };
    let iter = view
        .buffer()
        .iter_at_offset(byte_to_char(text, heading) as i32);
    let rect = view.iter_location(&iter);
    let x = (view.left_margin() - FOLD_BUTTON - 8).max(0);
    let y = rect.y() + (rect.height() - FOLD_BUTTON) / 2;
    view.move_overlay(&fold.button, x, y);
}

fn reposition_fold(view: &TextView) {
    let buffer = view.buffer();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    if let Some(f) = notataka_core::transcript_fold(&text) {
        position_fold_button(view, &text, f.heading);
    }
}

/// Like `install`, for a view that shows the text under a title.
pub fn install_body(view: &TextView) {
    install(view);
    if let Some(fold) = fold_for(view) {
        fold.body_only.set(true);
    }
    view.remove_css_class("notataka-blank");
    view.set_top_margin(EDITOR_TOP_MARGIN);
}

pub fn install(view: &TextView) {
    view.add_css_class("notataka-editor");
    view.set_top_margin(EDITOR_TOP_MARGIN);
    view.set_bottom_margin(EDITOR_BOTTOM_MARGIN);
    view.set_pixels_above_lines(EDITOR_LINE_PAD);
    view.set_pixels_below_lines(EDITOR_LINE_PAD);
    view.set_pixels_inside_wrap(EDITOR_LINE_PAD);
    view.set_left_margin(EDITOR_MIN_GUTTER);
    view.set_right_margin(EDITOR_MIN_GUTTER);

    let colors = ThemeColors::load();
    ensure_tags(&view.buffer(), &colors);
    install_fold(view);

    let snapping = Rc::new(Cell::new(false));
    let last = Rc::new(Cell::new(0usize));

    view.buffer().connect_changed({
        let view = view.downgrade();
        let snapping = snapping.clone();
        move |_| {
            if snapping.get() {
                return;
            }
            if let Some(view) = view.upgrade() {
                if let Some(fold) = fold_for(&view) {
                    fold.applied.replace(None);
                }
                apply_to(&view);
            }
        }
    });

    view.buffer()
        .connect_notify_local(Some("cursor-position"), {
            let view = view.downgrade();
            let snapping = snapping.clone();
            let last = last.clone();
            move |buf, _| {
                if snapping.get() {
                    return;
                }
                let Some(view) = view.upgrade() else {
                    return;
                };
                let text = buf
                    .text(&buf.start_iter(), &buf.end_iter(), true)
                    .to_string();
                let new_chars = buf.cursor_position().max(0) as usize;
                let snapped_chars = byte_to_char(
                    &text,
                    snap_caret(
                        &text,
                        char_to_byte(&text, last.get()),
                        char_to_byte(&text, new_chars),
                    ),
                );
                last.set(snapped_chars);
                if snapped_chars != new_chars {
                    snapping.set(true);
                    let iter = buf.iter_at_offset(snapped_chars as i32);
                    buf.place_cursor(&iter);
                    snapping.set(false);
                }
                if fold_for(&view).is_some_and(|f| f.folded.get()) {
                    snapping.set(true);
                    if park_caret_above_fold(&view) {
                        last.set(buf.cursor_position().max(0) as usize);
                    }
                    snapping.set(false);
                }
                apply_to(&view);
            }
        });

    // GTK4 has no notifiable width, but a TextView sets its horizontal
    // adjustment's page size to its allocated width on every allocation.
    let max_width = notataka_core::Config::load().editor.max_width;
    let watch = move |view: &TextView| {
        if let Some(adj) = view.hadjustment() {
            let view = view.downgrade();
            adj.connect_page_size_notify(move |_| {
                if let Some(view) = view.upgrade() {
                    queue_column(&view, max_width);
                }
            });
        }
    };
    watch(view);
    view.connect_hadjustment_notify(move |view| watch(view));
    apply_to(view);
}

pub fn recolor_and_apply(view: &TextView, colors: &ThemeColors) {
    ensure_tags(&view.buffer(), colors);
    apply_to(view);
}

/// Margins are set after the allocation that reported the new width, not
/// inside it, so the relayout they cause is not a resize during allocate.
fn queue_column(view: &TextView, max_width: i32) {
    let view = view.downgrade();
    glib::idle_add_local_once(move || {
        let Some(view) = view.upgrade() else {
            return;
        };
        let width = view.width();
        if width <= 0 {
            return;
        }
        let side = editor_side_margin(width, max_width);
        if view.left_margin() != side || view.right_margin() != side {
            view.set_left_margin(side);
            view.set_right_margin(side);
            reposition_fold(&view);
        }
    });
}

/// Style the note for where the caret is. The tags are only touched when they
/// would differ: GTK lays the text out again for every tag it is given, and
/// this runs on each key press and each move of the caret.
fn apply_to(view: &TextView) {
    let Some(fold) = fold_for(view) else {
        return;
    };
    let buffer = view.buffer();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    let body_only = fold.body_only.get();
    if !body_only {
        apply_blank(view, &text);
    }
    let headline = headline_span(&text).filter(|_| body_only);
    let caret = char_to_byte(&text, buffer.cursor_position().max(0) as usize);
    let hidden = update_fold(view, &fold, &text);
    let index = CharIndex::new(&text);
    let wanted: Vec<Tagged> = style_spans(&text, caret)
        .into_iter()
        .filter(|span| {
            !(matches!(span.kind, StyleKind::Heading { .. })
                && headline == Some((span.start, span.end)))
        })
        .map(|span| {
            let kind = match span.kind {
                // Markers show around the caret, and a body has none to see.
                StyleKind::Marker { .. } if body_only => StyleKind::Marker { hidden: true },
                kind => kind,
            };
            (tag_name(kind), span.start, span.end)
        })
        .chain(hidden.map(|(start, end)| (FOLDED, start, end)))
        .filter(|(_, start, end)| start < end)
        .map(|(tag, start, end)| (tag, index.char_at(start) as i32, index.char_at(end) as i32))
        .collect();
    if fold.applied.borrow().as_ref() != Some(&wanted) {
        buffer.remove_all_tags(&buffer.start_iter(), &buffer.end_iter());
        for &(tag, start, end) in &wanted {
            buffer.apply_tag_by_name(
                tag,
                &buffer.iter_at_offset(start),
                &buffer.iter_at_offset(end),
            );
        }
        fold.applied.replace(Some(wanted));
    }
    if let Some(f) = notataka_core::transcript_fold(&text) {
        position_fold_button(view, &text, f.heading);
    }
}

/// A blank note has no text to carry the headline tag, so the caret would be
/// body-sized until the first character lands. Size the whole (empty) view
/// like the headline instead, including the headline's extra space above.
fn apply_blank(view: &TextView, text: &str) {
    let blank = text.trim().is_empty();
    if blank == view.has_css_class("notataka-blank") {
        return;
    }
    if blank {
        view.add_css_class("notataka-blank");
        view.set_top_margin(EDITOR_TOP_MARGIN + heading_pixels_above(1) - EDITOR_LINE_PAD);
    } else {
        view.remove_css_class("notataka-blank");
        view.set_top_margin(EDITOR_TOP_MARGIN);
    }
}

fn tag_name(kind: StyleKind) -> &'static str {
    match kind {
        StyleKind::Heading { level: 1 } => "md-h1",
        StyleKind::Heading { level: 2 } => "md-h2",
        StyleKind::Heading { level: 3 } => "md-h3",
        StyleKind::Heading { level: 4 } => "md-h4",
        StyleKind::Heading { level: 5 } => "md-h5",
        StyleKind::Heading { .. } => "md-h6",
        StyleKind::Bold => "md-bold",
        StyleKind::Italic => "md-italic",
        StyleKind::Link => "md-link",
        StyleKind::Code => "md-code",
        StyleKind::Marker { hidden: true } => HIDDEN,
        StyleKind::Marker { hidden: false } => MARKER,
        StyleKind::Quote => "md-quote",
        StyleKind::ListMarker => "md-list",
    }
}

fn ensure_tags(buffer: &TextBuffer, colors: &ThemeColors) {
    let table = buffer.tag_table();
    if table.lookup("md-bold").is_none() {
        for level in 1..=6_u8 {
            table.add(
                &TextTag::builder()
                    .name(format!("md-h{level}"))
                    .weight(700)
                    .scale(heading_scale(level))
                    .pixels_above_lines(heading_pixels_above(level))
                    .build(),
            );
        }
        table.add(&TextTag::builder().name("md-bold").weight(700).build());
        table.add(
            &TextTag::builder()
                .name("md-italic")
                .style(PangoStyle::Italic)
                .build(),
        );
        table.add(
            &TextTag::builder()
                .name("md-link")
                .underline(Underline::Single)
                .build(),
        );
        table.add(&TextTag::builder().name("md-code").build());
        table.add(&TextTag::builder().name(MARKER).build());
        table.add(&TextTag::builder().name(HIDDEN).invisible(true).build());
        table.add(&TextTag::builder().name(FOLDED).invisible(true).build());
        table.add(&TextTag::builder().name("md-quote").build());
        table.add(&TextTag::builder().name("md-list").build());
    }
    recolor(&table, colors);
}

fn recolor(table: &gtk4::TextTagTable, colors: &ThemeColors) {
    let set_fg = |name: &str, color: &str| {
        if let Some(tag) = table.lookup(name) {
            tag.set_foreground(Some(color));
        }
    };
    for level in 1..=6 {
        set_fg(&format!("md-h{level}"), &colors.foreground);
    }
    set_fg("md-bold", &colors.foreground);
    set_fg("md-italic", &colors.foreground);
    set_fg("md-link", &colors.accent);
    set_fg("md-code", &colors.foreground);
    set_fg(MARKER, &colors.muted);
    set_fg("md-quote", &colors.muted);
    set_fg("md-list", &colors.muted);
    if let Some(tag) = table.lookup("md-code") {
        tag.set_background(Some(&colors.lighter_background));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gtk_test::with_gtk;

    /// How often `act` changed a tag in the buffer.
    fn tag_changes(buffer: &TextBuffer, act: impl FnOnce()) -> usize {
        let n = Rc::new(Cell::new(0));
        let added = buffer.connect_apply_tag({
            let n = n.clone();
            move |_, _, _, _| n.set(n.get() + 1)
        });
        let removed = buffer.connect_remove_tag({
            let n = n.clone();
            move |_, _, _, _| n.set(n.get() + 1)
        });
        act();
        buffer.disconnect(added);
        buffer.disconnect(removed);
        n.get()
    }

    fn hidden_at(buffer: &TextBuffer, offset: i32) -> bool {
        let tag = buffer.tag_table().lookup(HIDDEN).unwrap();
        buffer.iter_at_offset(offset).has_tag(&tag)
    }

    /// Every key press and arrow key styled the whole note again.
    #[test]
    fn the_caret_restyles_only_when_it_crosses_a_marker() {
        with_gtk(|| {
            let view = TextView::new();
            install(&view);
            let buffer = view.buffer();
            buffer.set_text("Title\n\nplain words and **bold** too");
            let at = |offset| buffer.place_cursor(&buffer.iter_at_offset(offset));
            at(8);
            assert_eq!(tag_changes(&buffer, || at(10)), 0, "plain text");
            assert!(hidden_at(&buffer, 23));
            assert!(tag_changes(&buffer, || at(27)) > 0, "into the bold word");
            assert!(!hidden_at(&buffer, 23), "its markers show");
            at(8);
            assert!(hidden_at(&buffer, 23), "and hide again");
        });
    }

    #[test]
    fn typing_styles_new_markup() {
        with_gtk(|| {
            let view = TextView::new();
            install(&view);
            let buffer = view.buffer();
            buffer.set_text("Title\n\n");
            buffer.place_cursor(&buffer.end_iter());
            buffer.insert_at_cursor("**bold** x");
            assert!(hidden_at(&buffer, 7));
            let bold = buffer.tag_table().lookup("md-bold").unwrap();
            assert!(buffer.iter_at_offset(10).has_tag(&bold));
        });
    }

    /// A space typed at either end of the headline was body-sized, and the
    /// caret beside it shrank until the next letter.
    #[test]
    fn a_space_on_the_headline_keeps_the_caret_size() {
        with_gtk(|| {
            for heading in ["Title", "# Title"] {
                let view = TextView::new();
                install(&view);
                let buffer = view.buffer();
                buffer.set_text(&format!("{heading}\n\nbody"));
                let end = heading.len() as i32;
                buffer.place_cursor(&buffer.iter_at_offset(end));
                let caret = || {
                    let iter = buffer.iter_at_offset(buffer.cursor_position());
                    view.cursor_locations(Some(&iter)).0.height()
                };
                let before = caret();
                buffer.insert_at_cursor(" ");
                assert_eq!(caret(), before, "after {heading:?}");
            }
            let view = TextView::new();
            install(&view);
            let buffer = view.buffer();
            buffer.set_text(" Title");
            let h1 = buffer.tag_table().lookup("md-h1").unwrap();
            assert!(buffer.start_iter().has_tag(&h1), "a leading space");
        });
    }
}
