//! The Space preview: a read-only look at a note, over the Library.

use gtk4::gdk::Key;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box, GestureClick, Label, Orientation, PolicyType, ScrolledWindow, TextView, WrapMode,
};

const MAX_WIDTH: i32 = 500;
const MAX_HEIGHT: i32 = 520;
/// Room left around the panel so the dimmed Library shows behind it.
const EDGE: i32 = 32;

pub struct Preview {
    /// The dimmed layer; an overlay child that covers the Library.
    pub root: Box,
    panel: Box,
    title: Label,
    meta: Label,
    view: TextView,
    scroll: ScrolledWindow,
}

impl Preview {
    pub fn new() -> Self {
        let title = Label::builder()
            .css_classes(["notataka-preview-title"])
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let meta = Label::builder()
            .css_classes(["notataka-meta"])
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let head = Box::new(Orientation::Vertical, 2);
        head.add_css_class("notataka-preview-head");
        head.append(&title);
        head.append(&meta);

        let view = TextView::builder()
            .wrap_mode(WrapMode::WordChar)
            .editable(false)
            .cursor_visible(false)
            .can_focus(false)
            .build();
        crate::md_style::install_body(&view);
        // The editor's page margins are for a whole window.
        view.set_top_margin(14);
        view.set_bottom_margin(14);
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build();

        let hints = Box::new(Orientation::Horizontal, 20);
        hints.add_css_class("notataka-hints");
        for (chord, action) in crate::hint_bar::PREVIEW_HINTS {
            hints.append(&crate::hint_bar::hint(chord, action));
        }

        let panel = Box::new(Orientation::Vertical, 0);
        panel.add_css_class("notataka-preview");
        panel.set_halign(Align::Center);
        panel.set_valign(Align::Center);
        panel.set_hexpand(true);
        panel.set_vexpand(true);
        panel.append(&head);
        panel.append(&scroll);
        panel.append(&hints);

        let root = Box::new(Orientation::Vertical, 0);
        root.add_css_class("notataka-preview-scrim");
        root.append(&panel);
        root.set_visible(false);

        Self {
            root,
            panel,
            title,
            meta,
            view,
            scroll,
        }
    }

    /// `width` and `height` are the space the Library has; the panel takes
    /// at most 500 by 520 of it, always in the centre.
    pub fn show(&self, title: &str, meta: &str, text: &str, width: i32, height: i32) {
        self.title.set_text(title);
        self.meta.set_text(meta);
        self.meta.set_visible(!meta.is_empty());
        let buffer = self.view.buffer();
        buffer.set_text(text);
        buffer.place_cursor(&buffer.start_iter());
        self.panel.set_size_request(
            (width - EDGE).clamp(200, MAX_WIDTH),
            (height - EDGE).clamp(160, MAX_HEIGHT),
        );
        self.root.set_visible(true);
        self.scroll.vadjustment().set_value(0.0);
    }

    pub fn hide(&self) {
        self.root.set_visible(false);
    }

    pub fn is_open(&self) -> bool {
        self.root.is_visible()
    }

    /// Page Up and Page Down move the text; other keys do nothing.
    pub fn scroll(&self, key: Key) {
        let adj = self.scroll.vadjustment();
        let page = adj.page_size() * 0.9;
        let by = match key {
            Key::Page_Up => -page,
            Key::Page_Down => page,
            _ => return,
        };
        let top = (adj.upper() - adj.page_size()).max(adj.lower());
        adj.set_value((adj.value() + by).clamp(adj.lower(), top));
    }

    /// A click on the dimmed layer, outside the panel.
    pub fn connect_dismissed(&self, f: impl Fn() + 'static) {
        let click = GestureClick::new();
        click.connect_pressed({
            let root = self.root.downgrade();
            let panel = self.panel.downgrade();
            move |_, _, x, y| {
                let (Some(root), Some(panel)) = (root.upgrade(), panel.upgrade()) else {
                    return;
                };
                let inside = root
                    .pick(x, y, gtk4::PickFlags::DEFAULT)
                    .is_some_and(|w| w == panel || w.is_ancestor(&panel));
                if !inside {
                    f();
                }
            }
        });
        self.root.add_controller(click);
    }
}

/// The text under the title: the note without its first line when that line
/// is the title, so the panel does not say it twice.
pub fn body_under_title<'a>(text: &'a str, title: &str) -> &'a str {
    let trimmed = text.trim_start_matches(['\n', '\r']);
    let (first, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
    let heading = first.trim().trim_start_matches('#').trim();
    if !title.is_empty() && heading == title.trim() {
        rest.trim_start_matches(['\n', '\r'])
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_line_is_dropped_from_the_body() {
        assert_eq!(body_under_title("# Plan\n\nFirst.\n", "Plan"), "First.\n");
        assert_eq!(body_under_title("Plan\nFirst.\n", "Plan"), "First.\n");
        assert_eq!(body_under_title("\n# Plan\n", "Plan"), "");
    }

    #[test]
    fn text_that_does_not_start_with_the_title_is_kept_whole() {
        let transcript = "so the thing is\nand then\n";
        assert_eq!(body_under_title(transcript, "Ramble"), transcript);
        assert_eq!(body_under_title("# Plan\n", ""), "# Plan\n");
    }

    #[test]
    fn the_first_line_of_the_body_is_not_a_headline() {
        crate::gtk_test::with_gtk(|| {
            let preview = Preview::new();
            let buffer = preview.view.buffer();
            let headline = buffer.tag_table().lookup("md-h1").unwrap();
            preview.show("Plan", "", "First.\n\n# Real\n", 800, 600);
            assert!(!buffer.start_iter().has_tag(&headline), "plain first line");
            assert!(
                buffer.iter_at_offset(10).has_tag(&headline),
                "a heading the note has is still one"
            );
        });
    }

    /// The editor's margin is for a whole window; an empty body must not
    /// bring it back for the next note.
    #[test]
    fn the_preview_keeps_its_own_top_margin() {
        crate::gtk_test::with_gtk(|| {
            let preview = Preview::new();
            for body in ["First.\n", "", "Next.\n"] {
                preview.show("Plan", "", body, 800, 600);
                assert_eq!(preview.view.top_margin(), 14, "body {body:?}");
            }
        });
    }

    /// The preview has no visible caret, so nothing in it is being edited.
    #[test]
    fn markup_on_the_first_line_is_hidden() {
        crate::gtk_test::with_gtk(|| {
            let preview = Preview::new();
            let buffer = preview.view.buffer();
            let hidden = buffer.tag_table().lookup("md-marker-hidden").unwrap();
            for body in [
                "## Section\n",
                "**bold** word\n",
                "[site](https://a.example)\n",
            ] {
                preview.show("Plan", "", body, 800, 600);
                assert!(buffer.start_iter().has_tag(&hidden), "body {body:?}");
            }
        });
    }
}
