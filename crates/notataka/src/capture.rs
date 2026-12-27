use std::cell::RefCell;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, Box, Orientation};

use crate::cleanup::CleanupBar;
use crate::ctx::Ctx;
use crate::editor::Editor;
use crate::theme_apply;

pub const CAPTURE_TITLE: &str = "Notataka Capture";

pub fn present(app: &Application, ctx: Rc<RefCell<Ctx>>) {
    if let Some(win) = app
        .windows()
        .into_iter()
        .find(|w| w.title().as_deref() == Some(CAPTURE_TITLE))
    {
        win.present();
        return;
    }
    let (window, editor) = build(app, ctx);
    window.present();
    editor.view.grab_focus();
}

/// The window with everything wired, not shown yet.
fn build(app: &Application, ctx: Rc<RefCell<Ctx>>) -> (ApplicationWindow, Rc<Editor>) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title(CAPTURE_TITLE)
        .default_width(640)
        .default_height(420)
        .resizable(true)
        .build();
    window.add_css_class("notataka-capture");
    theme_apply::apply(&window, &notataka_core::ThemeColors::load());

    let note = ctx.borrow().vault.create_note().expect("create note");
    let editor = Rc::new(Editor::new(ctx.clone(), note.path, false, ""));
    crate::editor::register_open(&editor, ctx.clone());

    let cleanup = CleanupBar::new(ctx.clone(), editor.clone());
    editor.prepend_note_action(&cleanup.root);
    editor.set_on_delete({
        let editor_weak = Rc::downgrade(&editor);
        // The editor and the window hold this hook.
        let window_weak = window.downgrade();
        let cleanup = cleanup.downgrade();
        let ctx = ctx.clone();
        move || {
            let (Some(editor), Some(window), Some(cleanup)) = (
                editor_weak.upgrade(),
                window_weak.upgrade(),
                cleanup.upgrade(),
            ) else {
                return;
            };
            // The window closes with the note, so there is no Undo to offer
            // here: a second press confirms instead.
            if !editor.trash_pressed() {
                return;
            }
            let path = editor.path();
            cleanup.abandon_note(&path);
            editor.cancel_pending_save();
            if path.exists() {
                let mut ctx = ctx.borrow_mut();
                if let Err(err) = ctx.vault.trash(&path) {
                    crate::ramble::announce_failure(&format!(
                        "Could not move this note to trash: {err}"
                    ));
                    return;
                }
                ctx.update_recents(|r| r.remove(&path));
            }
            // Detach the editor from the trashed path before closing, or the
            // close-request save flush would write the buffer back to it.
            let fresh = ctx.borrow().vault.create_note().expect("create note");
            editor.set_note(fresh.path, false, "");
            // The Note view may be on the same note.
            crate::editor::forget_everywhere(std::slice::from_ref(&path));
            window.close();
        }
    });

    let root = Box::new(Orientation::Vertical, 0);
    editor.root.set_vexpand(true);
    root.append(&editor.root);
    root.append(&crate::hint_bar::hint_bar(crate::hint_bar::CAPTURE_HINTS));
    window.set_child(Some(&root));

    let key = gtk4::EventControllerKey::new();
    {
        let window = window.downgrade();
        let editor = editor.clone();
        let ctx = ctx.clone();
        let cleanup = cleanup.clone();
        key.set_propagation_phase(gtk4::PropagationPhase::Capture);
        key.connect_key_pressed(move |_, key, _, state| {
            let Some(window) = window.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if cleanup.handle_key(key, state) {
                return glib::Propagation::Stop;
            }
            if crate::keys::is_help_key(key, state) {
                crate::keys::show(&window);
                return glib::Propagation::Stop;
            }
            let ctrl = state.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
            let enter = key == gtk4::gdk::Key::Return || key == gtk4::gdk::Key::KP_Enter;
            // Both keys save first. A failed write keeps the window open
            // (the save glyph shows the error) instead of discarding the text.
            if ctrl && enter {
                if persist_or_keep_open(&editor, &ctx) {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            // Listed for the editor in Ctrl+?, so it works here too.
            if ctrl && matches!(key, gtk4::gdk::Key::f | gtk4::gdk::Key::F) {
                editor.open_find();
                return glib::Propagation::Stop;
            }
            if key == gtk4::gdk::Key::Escape {
                if editor.close_find() {
                    return glib::Propagation::Stop;
                }
                if persist_or_keep_open(&editor, &ctx) {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    window.add_controller(key);
    window.connect_close_request({
        let cleanup = cleanup.clone();
        let editor = editor.clone();
        let ctx = ctx.clone();
        move |_| {
            if !persist_or_keep_open(&editor, &ctx) {
                return glib::Propagation::Stop;
            }
            cleanup.shutdown();
            // Closed for good: no job result lands in this buffer again.
            editor.retire();
            glib::Propagation::Proceed
        }
    });
    (window, editor)
}

/// Writes the buffer if it should be persisted. Returns whether the window
/// may close: true when nothing needed saving or the write succeeded.
fn persist_or_keep_open(editor: &Editor, ctx: &Rc<RefCell<Ctx>>) -> bool {
    let text = editor.text();
    if !notataka_core::should_persist_note(&text, editor.on_disk()) {
        return true;
    }
    match editor.force_write(&mut ctx.borrow_mut()) {
        Ok(()) => true,
        Err(err) => {
            crate::ramble::announce_failure(&format!(
                "Could not save this note, so the window stays open: {err}"
            ));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gtk_test::{settle, with_gtk};

    /// Every capture used to leave its editor in memory.
    #[test]
    fn closing_the_window_frees_it_and_its_editor() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let ctx = Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
            let app = crate::gtk_test::app();
            let (window, editor) = build(&app, Rc::new(RefCell::new(ctx)));
            let gone_window = window.downgrade();
            let gone_editor = Rc::downgrade(&editor);
            let gone_view = editor.view.downgrade();
            drop(editor);
            window.emit_by_name::<bool>("close-request", &[]);
            window.destroy();
            drop(window);
            settle();
            assert!(gone_window.upgrade().is_none(), "the window");
            assert!(gone_editor.upgrade().is_none(), "the editor");
            assert!(gone_view.upgrade().is_none(), "the text view");
        });
    }
}
