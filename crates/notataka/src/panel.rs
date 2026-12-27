use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box, Label, ListBox, ListBoxRow, Orientation,
    PolicyType, ScrolledWindow,
};
use notataka_core::{notes_from_recents, Note};

use crate::ctx::Ctx;
use crate::theme_apply;
use crate::window;

pub const PANEL_TITLE: &str = "Notataka Panel";

pub fn present(app: &Application, ctx: Rc<RefCell<Ctx>>) {
    if let Some(win) = app
        .windows()
        .into_iter()
        .find(|w| w.title().as_deref() == Some(PANEL_TITLE))
    {
        let _ = win.activate_action("win.refresh", None);
        win.present();
        return;
    }

    let window = ApplicationWindow::builder()
        .application(app)
        .title(PANEL_TITLE)
        .default_width(320)
        .default_height(800)
        .resizable(true)
        .build();
    window.add_css_class("notataka-panel");
    theme_apply::apply(&window, &notataka_core::ThemeColors::load());

    let root = Box::new(Orientation::Vertical, 0);
    root.add_css_class("notataka-list");
    let list = ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Single);
    list.set_activate_on_single_click(false);
    let list_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .child(&list)
        .build();
    let empty = Label::builder()
        .label("No recent notes")
        .css_classes(["notataka-empty"])
        .margin_top(24)
        .margin_bottom(24)
        .halign(Align::Center)
        .build();
    root.append(&list_scroll);
    root.append(&empty);
    window.set_child(Some(&root));

    let notes: Rc<RefCell<Vec<Note>>> = Rc::new(RefCell::new(Vec::new()));
    rebuild_list(&ctx, &list, &empty, &notes);

    {
        let ctx = ctx.clone();
        let notes = notes.clone();
        let app = app.clone();
        list.connect_row_activated(move |_, row| {
            let idx = row.index();
            if idx < 0 {
                return;
            }
            let path = {
                let notes = notes.borrow();
                let Some(note) = notes.get(idx as usize) else {
                    return;
                };
                note.path.clone()
            };
            window::present_path(&app, ctx.clone(), Some(&path));
        });
    }

    let key = gtk4::EventControllerKey::new();
    {
        let window = window.downgrade();
        key.set_propagation_phase(gtk4::PropagationPhase::Capture);
        key.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    window.add_controller(key);

    {
        // Weak: GTK does not free a window's actions with the window.
        let ctx = ctx.clone();
        let list = list.downgrade();
        let empty = empty.downgrade();
        let notes = notes.clone();
        let refresh = gio::SimpleAction::new("refresh", None);
        refresh.connect_activate(move |_, _| {
            if let (Some(list), Some(empty)) = (list.upgrade(), empty.upgrade()) {
                rebuild_list(&ctx, &list, &empty, &notes);
            }
        });
        window.add_action(&refresh);
    }

    window.connect_notify_local(Some("is-active"), {
        let ctx = ctx.clone();
        let list = list.clone();
        let empty = empty.clone();
        let notes = notes.clone();
        move |w, _| {
            if w.is_active() {
                rebuild_list(&ctx, &list, &empty, &notes);
            }
        }
    });

    window.present();
    if let Some(row) = list.row_at_index(0) {
        list.select_row(Some(&row));
        row.grab_focus();
    } else {
        list.grab_focus();
    }
}

fn rebuild_list(
    ctx: &Rc<RefCell<Ctx>>,
    list: &ListBox,
    empty: &Label,
    notes: &Rc<RefCell<Vec<Note>>>,
) {
    let selected = list.selected_row().and_then(|row| {
        notes
            .borrow()
            .get(row.index() as usize)
            .map(|n| n.path.clone())
    });
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let mut ctx = ctx.borrow_mut();
    ctx.reload_recents();
    let found = notes_from_recents(&ctx.vault, &ctx.recents);
    empty.set_visible(found.is_empty());
    for note in &found {
        list.append(&row_for(note));
    }
    notes.replace(found);
    let keep = selected.and_then(|path| {
        notes
            .borrow()
            .iter()
            .position(|n| n.path == path)
            .and_then(|idx| list.row_at_index(idx as i32))
    });
    if let Some(row) = keep.or_else(|| list.row_at_index(0)) {
        list.select_row(Some(&row));
    }
}

fn row_for(note: &Note) -> ListBoxRow {
    let row = ListBoxRow::new();
    let col = Box::new(Orientation::Vertical, 2);
    col.set_margin_start(10);
    col.set_margin_end(10);
    col.set_margin_top(8);
    col.set_margin_bottom(8);
    let title = Label::builder()
        .label(&note.title)
        .halign(Align::Start)
        .xalign(0.0)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .build();
    // The same date and `raw` tag as a Library tile.
    let meta = Box::new(Orientation::Horizontal, 8);
    meta.append(
        &Label::builder()
            .label(notataka_core::row_date(note.modified, chrono::Local::now()))
            .css_classes(["notataka-meta"])
            .build(),
    );
    if note.raw {
        meta.append(
            &Label::builder()
                .label("raw")
                .css_classes(["notataka-raw"])
                .build(),
        );
    }
    col.append(&title);
    col.append(&meta);
    row.set_child(Some(&col));
    row
}
