//! The "Older notes" line of the Library grid. It lives in the first
//! cell of a grid row of its own, so it scrolls with the notes, and draws
//! across the whole row: GTK's grid has no cells wider than a column.

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{Box, Button, Image, Label, Orientation};

use crate::icons;

/// Left and right padding of a grid cell together (`theme_apply.rs`).
pub const CELL_PADDING: i32 = 8;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FoldLine {
        pub button: Button,
        pub caret: Image,
        pub count: Label,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FoldLine {
        const NAME: &'static str = "NotatakaFoldLine";
        type Type = super::FoldLine;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for FoldLine {
        fn constructed(&self) {
            self.parent_constructed();
            self.caret.set_pixel_size(icons::PIXEL_SIZE);
            self.count.add_css_class("notataka-meta");
            let row = Box::new(Orientation::Horizontal, 8);
            row.append(&self.caret);
            row.append(
                &Label::builder()
                    .label("Older notes")
                    .css_classes(["notataka-fold-title"])
                    .build(),
            );
            row.append(&self.count);
            self.button.set_child(Some(&row));
            self.button.set_has_frame(false);
            self.button.add_css_class("notataka-fold-row");
            self.button.set_parent(&*self.obj());
        }

        fn dispose(&self) {
            self.button.unparent();
        }
    }

    impl WidgetImpl for FoldLine {
        fn measure(&self, orientation: Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == Orientation::Horizontal {
                // The line must not make the grid's columns wider.
                return (0, 0, -1, -1);
            }
            let (min, natural, _, _) = self.button.measure(orientation, -1);
            (min, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let cell = self.obj().parent();
            let grid = cell.as_ref().and_then(|c| c.parent());
            let across = match (&cell, &grid) {
                // From this cell to the end of the row's last one. A cell's
                // width leaves out its padding.
                (Some(cell), Some(grid)) if cell.width() > 0 => {
                    let pitch = cell.width() + CELL_PADDING;
                    let columns = (f64::from(grid.width()) / f64::from(pitch)).round();
                    pitch * columns as i32 - CELL_PADDING
                }
                _ => width,
            };
            let (min, _, _, _) = self.button.measure(Orientation::Horizontal, -1);
            self.button
                .allocate(across.max(width).max(min), height, -1, None);
        }
    }
}

glib::wrapper! {
    pub struct FoldLine(ObjectSubclass<imp::FoldLine>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl FoldLine {
    pub fn new(on_click: impl Fn() + 'static) -> Self {
        let line: Self = glib::Object::new();
        line.imp().button.connect_clicked(move |_| on_click());
        line
    }

    /// The caret (down when `open`) and the count of older notes.
    pub fn show(&self, open: bool, older: usize) {
        let imp = self.imp();
        imp.caret.set_icon_name(Some(if open {
            icons::CARET_DOWN
        } else {
            icons::CARET_RIGHT
        }));
        imp.count
            .set_text(&notataka_core::older_fold_message(older));
    }

    pub fn focus_line(&self) {
        self.imp().button.grab_focus();
    }

    pub fn line_focused(&self) -> bool {
        self.imp().button.has_focus()
    }
}
