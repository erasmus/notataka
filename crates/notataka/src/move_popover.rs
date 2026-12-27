//! Pick a folder for the open note or the selection (`Ctrl+Shift+M`), or name
//! a new one for it. What the list offers is `notataka_core::move_choices`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::gdk::Key;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box, Image, Label, ListBox, ListBoxRow, Orientation, PolicyType, Popover,
    ScrolledWindow, SearchEntry, Viewport,
};
use notataka_core::{MoveChoice, FOLDER_NAME_HINT, NO_FOLDER_LABEL};

use crate::icons;

/// More folders than fit in this scroll.
const LIST_MAX_HEIGHT: i32 = 320;

#[derive(Clone)]
pub struct MovePopover(Rc<Inner>);

struct Inner {
    popover: Popover,
    entry: SearchEntry,
    list: ListBox,
    viewport: Viewport,
    scroll: ScrolledWindow,
    hint: Label,
    folders: RefCell<Vec<String>>,
    /// The rows of `list`, in order.
    choices: RefCell<Vec<MoveChoice>>,
    /// The field takes a new folder's name, not a search.
    naming: Cell<bool>,
    on_pick: std::boxed::Box<dyn Fn(Option<String>)>,
    /// What had the keyboard when the popover opened; Esc gives it back.
    came_from: RefCell<Option<gtk4::Widget>>,
}

fn choice_row(choice: &MoveChoice, naming: bool) -> ListBoxRow {
    let (icon, text) = match choice {
        MoveChoice::NoFolder => (icons::LIBRARY, NO_FOLDER_LABEL.to_string()),
        MoveChoice::Folder(name) if naming => (
            icons::FOLDER,
            format!("Use the folder \u{201c}{name}\u{201d}"),
        ),
        MoveChoice::Folder(name) => (icons::FOLDER, name.clone()),
        MoveChoice::Create(name) => (
            icons::PLUS,
            format!("Create \u{201c}{name}\u{201d} and move here"),
        ),
        MoveChoice::AskName => (icons::PLUS, "New folder\u{2026}".to_string()),
    };
    let row = Box::new(Orientation::Horizontal, 8);
    row.set_margin_start(6);
    row.set_margin_end(6);
    row.set_margin_top(3);
    row.set_margin_bottom(3);
    row.append(
        &Image::builder()
            .icon_name(icon)
            .pixel_size(icons::PIXEL_SIZE)
            .build(),
    );
    row.append(
        &Label::builder()
            .label(text)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(36)
            .build(),
    );
    ListBoxRow::builder().child(&row).build()
}

impl MovePopover {
    /// Opens below `parent`, lined up with its `side`.
    pub fn new(
        parent: &impl IsA<gtk4::Widget>,
        side: Align,
        on_pick: impl Fn(Option<String>) + 'static,
    ) -> Self {
        let entry = SearchEntry::new();
        icons::style_search(&entry);
        let list = ListBox::new();
        list.set_selection_mode(gtk4::SelectionMode::Single);
        let viewport = Viewport::builder().child(&list).build();
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(LIST_MAX_HEIGHT)
            .child(&viewport)
            .build();
        let hint = Label::builder()
            .css_classes(["notataka-meta"])
            .visible(false)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(36)
            .build();
        let col = Box::new(Orientation::Vertical, 6);
        col.set_margin_start(8);
        col.set_margin_end(8);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.set_width_request(260);
        col.append(&entry);
        col.append(&scroll);
        col.append(&hint);
        let popover = Popover::builder()
            .child(&col)
            .has_arrow(false)
            .halign(side)
            .build();
        popover.set_parent(parent);
        let inner = Rc::new(Inner {
            popover,
            entry,
            list,
            viewport,
            scroll,
            hint,
            folders: RefCell::default(),
            choices: RefCell::default(),
            naming: Cell::new(false),
            on_pick: std::boxed::Box::new(on_pick),
            came_from: RefCell::new(None),
        });
        // Weak: these closures hang off widgets that `inner` holds.
        let on = |f: fn(&Inner)| {
            let weak = Rc::downgrade(&inner);
            move || {
                if let Some(inner) = weak.upgrade() {
                    f(&inner);
                }
            }
        };
        // Not `search-changed`, which lags behind the typing: Enter must act
        // on the text as it is.
        inner.entry.connect_changed({
            let on = on(Inner::fill);
            move |_| on()
        });
        // GtkSearchEntry keeps Esc for itself, so the popover never sees it.
        inner.entry.connect_stop_search({
            let on = on(|this| {
                this.popover.popdown();
                let back = this.came_from.take();
                if let Some(widget) = back {
                    widget.grab_focus();
                }
            });
            move |_| on()
        });
        inner.entry.connect_activate({
            let on = on(Inner::pick_selected);
            move |_| on()
        });
        inner.list.connect_row_activated({
            let on = on(Inner::pick_selected);
            move |list, row| {
                list.select_row(Some(row));
                on();
            }
        });
        // The arrows choose a row while the keyboard stays in the field.
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let up = on(|this| this.step(-1));
            let down = on(|this| this.step(1));
            move |_, key, _, _| {
                match key {
                    Key::Up => up(),
                    Key::Down => down(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        inner.entry.add_controller(keys);
        Self(inner)
    }

    /// Pick a folder, or type a new one's name.
    pub fn open(&self, folders: &[String]) {
        self.0.present(folders, false);
    }

    /// Straight to naming a new folder.
    pub fn open_naming(&self, folders: &[String]) {
        self.0.present(folders, true);
    }
}

impl Inner {
    fn present(&self, folders: &[String], naming: bool) {
        self.folders.replace(folders.to_vec());
        self.came_from
            .replace(self.popover.root().and_then(|r| r.focus()));
        self.set_naming(naming);
        self.popover.popup();
        self.entry.grab_focus();
    }

    fn set_naming(&self, naming: bool) {
        self.naming.set(naming);
        self.entry.set_placeholder_text(Some(if naming {
            "Name the new folder"
        } else {
            "Move to, or name a new folder"
        }));
        icons::set_entry_icon(
            &self.entry,
            if naming { icons::FOLDER } else { icons::SEARCH },
        );
        self.entry.set_text("");
        self.fill();
    }

    fn step(&self, by: i32) {
        let at = self.list.selected_row().map_or(-1, |row| row.index());
        if let Some(row) = self.list.row_at_index((at + by).max(0)) {
            self.list.select_row(Some(&row));
            self.viewport.scroll_to(&row, None);
        }
    }

    fn fill(&self) {
        let typed = self.entry.text();
        let naming = self.naming.get();
        let choices = if naming {
            notataka_core::name_choices(&self.folders.borrow(), &typed)
        } else {
            notataka_core::move_choices(&self.folders.borrow(), &typed)
        };
        self.list.remove_all();
        for choice in &choices {
            self.list.append(&choice_row(choice, naming));
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        // Nothing to offer for a text means it cannot be a name.
        self.hint
            .set_visible(choices.is_empty() && !typed.trim().is_empty());
        self.hint.set_text(FOLDER_NAME_HINT);
        self.scroll.set_visible(!choices.is_empty());
        self.choices.replace(choices);
    }

    fn pick_selected(&self) {
        let Some(row) = self.list.selected_row() else {
            return;
        };
        let choice = usize::try_from(row.index())
            .ok()
            .and_then(|i| self.choices.borrow().get(i).cloned());
        match choice {
            Some(MoveChoice::NoFolder) => self.finish(None),
            Some(MoveChoice::Folder(name) | MoveChoice::Create(name)) => self.finish(Some(name)),
            Some(MoveChoice::AskName) => {
                self.set_naming(true);
                self.entry.grab_focus();
            }
            None => {}
        }
    }

    fn finish(&self, folder: Option<String>) {
        self.popover.popdown();
        (self.on_pick)(folder);
    }
}
