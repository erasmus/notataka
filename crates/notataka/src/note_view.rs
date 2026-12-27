//! The Note view: one note and nothing else. Switching notes is the
//! Library's job; `Esc` goes back there.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use gtk4::gdk::{Key, ModifierType};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Box, Orientation};
use notataka_core::{search, Location, Note};

use crate::cleanup::CleanupBar;
use crate::ctx::Ctx;
use crate::editor::Editor;
use crate::move_popover::MovePopover;
use crate::note_ops::{self, Trashed};
use crate::pill::Pill;
use crate::trash::next_after_trashing;

/// Called with the message to show and the notes an Undo brings back.
type OnTrashed = std::boxed::Box<dyn Fn(&str, Vec<Trashed>)>;

/// What the Note view asks of the window.
pub struct NoteHooks {
    /// The open note (or trashed note) is gone: show the Library.
    pub leave: std::boxed::Box<dyn Fn()>,
    /// The open note went to the trash: show the Library with this message
    /// and an Undo for these notes.
    pub trashed: OnTrashed,
}

#[derive(Clone)]
pub struct NoteView(Rc<Inner>);

pub struct Inner {
    pub root: Box,
    ctx: Rc<RefCell<Ctx>>,
    editor: Rc<Editor>,
    cleanup: CleanupBar,
    pill: Pill,
    hooks: NoteHooks,
    location: RefCell<Location>,
    mover: RefCell<Option<MovePopover>>,
    /// The note a transcript link was clicked in; `back_button` returns to it.
    return_to: RefCell<Option<PathBuf>>,
    /// The open note's folder; opens the move picker. Not in the trash or a
    /// transcript.
    pin_button: gtk4::Button,
    folder_button: gtk4::Button,
    folder_name: gtk4::Label,
    /// `‹ Back to the note`, only over a transcript opened from its note.
    back_button: gtk4::Button,
    /// The key strips for a note, a trashed note and a transcript.
    hint_bars: [Box; 3],
}

impl std::ops::Deref for NoteView {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl NoteView {
    /// `open` picks the note the editor starts on. The caller still calls
    /// `open_path` for it once `root` is in a window, so the editor can take
    /// focus and the note is touched in recents.
    pub fn new(ctx: Rc<RefCell<Ctx>>, open: Option<&Path>, hooks: NoteHooks) -> Self {
        let (initial_path, initial_on_disk, initial_content) = {
            let ctx_ref = ctx.borrow();
            // Never attach the editor to a note whose contents could not be
            // read, or the first keystroke would overwrite it with an empty body.
            let requested = open
                .filter(|p| p.exists())
                .and_then(|p| read_note(&ctx_ref, p).map(|c| (p.to_path_buf(), true, c)));
            requested.unwrap_or_else(|| {
                newest_first(&ctx_ref)
                    .iter()
                    .find_map(|note| {
                        read_note(&ctx_ref, &note.path).map(|c| (note.path.clone(), true, c))
                    })
                    .unwrap_or_else(|| {
                        let note = ctx_ref.vault.create_note().expect("create note");
                        (note.path, false, String::new())
                    })
            })
        };
        let editor = Rc::new(Editor::new(
            ctx.clone(),
            initial_path,
            initial_on_disk,
            &initial_content,
        ));
        crate::editor::register_open(&editor, ctx.clone());
        editor.root.set_hexpand(true);
        editor.root.set_vexpand(true);
        let cleanup = CleanupBar::new(ctx.clone(), editor.clone());
        editor.prepend_note_action(&cleanup.root);
        let pill = editor.pill.clone();
        let library_button = gtk4::Button::builder()
            .icon_name(crate::icons::LIBRARY)
            .tooltip_text("Library (Esc)")
            .action_name("win.show-library")
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon"])
            .build();
        let back_button = gtk4::Button::builder()
            .label("\u{2039} Back to the note")
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon"])
            .visible(false)
            .build();
        let folder_name = gtk4::Label::builder()
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .build();
        let folder_row = Box::new(Orientation::Horizontal, 6);
        folder_row.append(
            &gtk4::Image::builder()
                .icon_name(crate::icons::FOLDER)
                .pixel_size(crate::icons::PIXEL_SIZE)
                .build(),
        );
        folder_row.append(&folder_name);
        let folder_button = gtk4::Button::builder()
            .child(&folder_row)
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon", "notataka-note-folder"])
            .build();
        let pin_button = gtk4::Button::builder()
            .icon_name(crate::icons::PIN)
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon"])
            .build();
        let corner = Box::new(Orientation::Horizontal, 2);
        corner.append(&library_button);
        corner.append(&pin_button);
        corner.append(&folder_button);
        corner.append(&back_button);
        editor.add_corner_start(&corner);

        let root = Box::new(Orientation::Vertical, 0);
        root.append(&editor.root);
        // One strip for each kind of note shown; `show_hints` picks.
        let hint_bars = [
            crate::hint_bar::hint_bar(crate::hint_bar::NOTE_HINTS),
            crate::hint_bar::hint_bar(crate::hint_bar::TRASHED_NOTE_HINTS),
            crate::hint_bar::hint_bar(crate::hint_bar::TRANSCRIPT_HINTS),
        ];
        for bar in &hint_bars {
            root.append(bar);
        }

        let view = NoteView(Rc::new(Inner {
            root,
            ctx,
            editor,
            cleanup,
            pill,
            hooks,
            location: RefCell::new(Location::Top),
            return_to: RefCell::new(None),
            mover: RefCell::new(None),
            pin_button,
            folder_button,
            folder_name,
            back_button,
            hint_bars,
        }));
        view.wire(&corner);
        view.show_hints();
        view.show_folder();
        view
    }

    fn weak(&self) -> Weak<Inner> {
        Rc::downgrade(&self.0)
    }

    fn upgrade(weak: &Weak<Inner>) -> Option<NoteView> {
        weak.upgrade().map(NoteView)
    }

    /// The key strip for what is open: a note, a trashed note or a transcript.
    fn show_hints(&self) {
        let shown = match *self.location.borrow() {
            Location::Trash => 1,
            Location::Transcripts => 2,
            _ => 0,
        };
        for (i, bar) in self.hint_bars.iter().enumerate() {
            bar.set_visible(i == shown);
        }
    }

    fn in_trash(&self) -> bool {
        *self.location.borrow() == Location::Trash
    }

    /// Trash and Transcripts: nothing there is edited, pinned, or saved.
    fn read_only(&self) -> bool {
        matches!(
            *self.location.borrow(),
            Location::Trash | Location::Transcripts
        )
    }

    /// The note in the editor.
    pub fn open_note(&self) -> PathBuf {
        self.editor.path()
    }

    #[cfg(test)]
    pub fn editor_view(&self) -> &gtk4::TextView {
        &self.editor.view
    }

    pub fn focus_editor(&self) {
        self.editor.view.grab_focus();
    }

    /// A callback that runs `f` on this view while it is alive.
    fn call(&self, f: fn(&NoteView)) -> impl Fn() + 'static {
        let weak = self.weak();
        move || {
            if let Some(v) = NoteView::upgrade(&weak) {
                f(&v);
            }
        }
    }

    /// The move popover and the editor's note buttons.
    fn wire(&self, corner: &Box) {
        self.cleanup.set_on_reprocessed({
            let pill = self.pill.clone();
            move |path, before| {
                let errors = pill.downgrade();
                pill.show("Cleaned up again", move || {
                    let restored = crate::editor::update_open_note(&path, |_| before.clone());
                    if restored == 0 && !path.exists() {
                        // Moved or trashed since, by an action still on offer.
                        if let Some(pill) = errors.upgrade() {
                            pill.error("Could not undo: the note is somewhere else now");
                        }
                    } else if restored == 0 {
                        if let Err(err) = notataka_core::vault::write_atomic(&path, &before) {
                            eprintln!("notataka: undo failed: {err}");
                        }
                    }
                });
            }
        });
        self.editor.connect_text_changed({
            let pill = self.pill.clone();
            move || pill.text_edited()
        });
        self.pin_button.connect_clicked({
            let on = self.call(|v| v.toggle_pin());
            move |_| on()
        });
        self.editor.set_on_transcript_link({
            let weak = self.weak();
            move |stem| {
                if let Some(v) = NoteView::upgrade(&weak) {
                    v.open_transcript_from_note(&stem);
                }
            }
        });
        self.back_button.connect_clicked({
            let on = self.call(|v| {
                let back = v.return_to.borrow().clone();
                v.set_return_to(None);
                match back {
                    Some(note) if note.exists() => v.open_path(&note),
                    _ => (v.hooks.leave)(),
                }
            });
            move |_| on()
        });

        self.folder_button.connect_clicked({
            let on = self.call(|v| v.open_mover());
            move |_| on()
        });
        let mover = MovePopover::new(corner, gtk4::Align::Start, {
            let weak = self.weak();
            move |folder| {
                if let Some(v) = NoteView::upgrade(&weak) {
                    v.move_open(folder);
                }
            }
        });
        self.mover.replace(Some(mover));

        self.editor.set_on_restore(self.call(|v| v.restore_open()));
        self.editor.set_on_delete_forever(self.call(|v| {
            if v.editor.delete_forever_pressed() {
                v.delete_forever_open();
            }
        }));
        self.editor.set_on_delete(self.call(|v| v.trash_open()));
    }

    fn open_mover(&self) {
        if self.read_only() {
            return;
        }
        let folders =
            notataka_core::list_folders(self.ctx.borrow().vault.root()).unwrap_or_default();
        if let Some(mover) = self.mover.borrow().as_ref() {
            mover.open(&folders);
        }
    }

    /// Name the open note's folder in the corner: only the icon for a note
    /// outside every folder. Call it whenever the editor's path changed.
    fn show_folder(&self) {
        self.show_pin();
        let folder = notataka_core::folder_of(self.ctx.borrow().vault.root(), &self.editor.path());
        self.folder_button.set_visible(!self.read_only());
        self.folder_button
            .set_tooltip_text(Some(if folder.is_some() {
                "Move to another folder (Ctrl+Shift+M)"
            } else {
                "Put in a folder (Ctrl+Shift+M)"
            }));
        self.folder_name.set_visible(folder.is_some());
        self.folder_name.set_text(folder.as_deref().unwrap_or(""));
    }

    /// The pin in the corner: dimmed until the note is pinned.
    fn show_pin(&self) {
        let pinned =
            notataka_core::Pins::load(&notataka_core::pins_path()).contains(&self.editor.path());
        let button = &self.pin_button;
        button.set_visible(!self.read_only());
        button.set_tooltip_text(Some(if pinned {
            "Unpin (Ctrl+Shift+P)"
        } else {
            "Pin (Ctrl+Shift+P)"
        }));
        if pinned {
            button.add_css_class("notataka-pinned");
            button.remove_css_class("notataka-dimmed");
        } else {
            button.remove_css_class("notataka-pinned");
            button.add_css_class("notataka-dimmed");
        }
    }

    /// The move popover picked `folder` (`None` is the vault root).
    fn move_open(&self, folder: Option<String>) {
        let open = self.editor.path();
        let root = self.ctx.borrow().vault.root().to_path_buf();
        if notataka_core::folder_of(&root, &open) == folder {
            self.pill
                .notice(&notataka_core::already_there_message(1, folder.as_deref()));
            return;
        }
        let new_dir = folder
            .as_deref()
            .map(|name| root.join(name))
            .filter(|dir| !dir.exists());
        let title = notataka_core::title_from_markdown(&self.editor.text());
        let paths = [open.clone()];
        let out = {
            let mut ctx = self.ctx.borrow_mut();
            // A note still transcribing or being cleaned up is found by path
            // when the job lands; moving it now would lose the result.
            if !note_ops::busy_among(&ctx, &paths, self.cleanup.busy_path().as_deref()).is_empty() {
                self.pill
                    .notice("Wait for the transcript or cleanup to finish before moving this note");
                return;
            }
            self.editor.flush_to_disk(&mut ctx);
            // A note not on disk yet is just pointed at the new folder.
            note_ops::move_notes(
                &mut ctx,
                &notataka_core::pins_path(),
                &paths,
                folder.as_deref(),
                Some(&open),
            )
        };
        if let Some(reason) = &out.failure {
            self.pill.error(&format!("Could not move: {reason}"));
        }
        if let Some((_, dest)) = out.moved.first() {
            self.editor.replace_path(dest.clone());
            // Any other editor on the note (a capture window) follows too.
            crate::editor::follow_everywhere(&out.moved);
            self.show_folder();
            if dest.exists() {
                self.relink_open(dest);
                self.cleanup.prepare_note(dest);
                // As in the Library. Last: relinking edits the text.
                let message = notataka_core::move_message(1, &title, folder.as_deref(), 0);
                let weak = self.weak();
                let moved = out.moved.clone();
                self.pill.show(&message, move || {
                    if let Some(v) = NoteView::upgrade(&weak) {
                        v.undo_move(&moved, new_dir.as_deref());
                    }
                });
            }
        }
        self.focus_editor();
    }

    /// Put the moved note back, and remove the folder the move made. The
    /// editor may be on another note by now.
    fn undo_move(&self, moved: &[(PathBuf, PathBuf)], made: Option<&Path>) {
        let now: Vec<PathBuf> = moved.iter().map(|(_, to)| to.clone()).collect();
        let back = {
            let mut ctx = self.ctx.borrow_mut();
            if !note_ops::busy_among(&ctx, &now, self.cleanup.busy_path().as_deref()).is_empty() {
                self.pill.notice(&notataka_core::busy_left_message(1));
                return;
            }
            if now.contains(&self.editor.path()) {
                self.editor.flush_to_disk(&mut ctx);
            }
            note_ops::undo_moves(&mut ctx, &notataka_core::pins_path(), moved)
        };
        if let Some(dir) = made {
            // Only ever removes an empty directory.
            let _ = std::fs::remove_dir(dir);
        }
        self.follow_moves(&back.moved);
        crate::editor::follow_everywhere(&back.moved);
        if let Some(reason) = &back.failure {
            self.pill.error(&format!("Could not move: {reason}"));
        }
        self.focus_editor();
    }

    /// `Ctrl+N`: a new note in the open note's folder.
    fn new_note(&self) {
        if self.read_only() {
            return;
        }
        let folder = notataka_core::folder_of(self.ctx.borrow().vault.root(), &self.editor.path());
        self.new_note_in(folder.as_deref());
    }

    /// A fresh note in `folder`, shown in the editor.
    pub fn new_note_in(&self, folder: Option<&str>) {
        self.leave_read_only();
        if !self.save_or_say() {
            return;
        }
        let note = self
            .ctx
            .borrow()
            .vault
            .create_note_in(folder)
            .expect("create note");
        self.editor.set_note(note.path, false, "");
        self.show_folder();
        self.focus_editor();
    }

    /// Show a trashed note or a stored transcript. `false` when the open note
    /// could not be saved or `path` could not be read: the view stays put.
    pub fn open_in(&self, location: Location, path: &Path) -> bool {
        if !self.read_only() && !self.save_or_say() {
            return false;
        }
        let Some(content) = self.read_or_say(path) else {
            return false;
        };
        self.set_return_to(None);
        // Read-only before the text goes in: nothing here is ever written.
        self.editor.set_trash_mode(location == Location::Trash);
        self.editor.set_view_only(location == Location::Transcripts);
        self.location.replace(location);
        self.show_hints();
        self.editor.set_note(path.to_path_buf(), true, &content);
        self.show_folder();
        self.focus_editor();
        true
    }

    fn set_return_to(&self, note: Option<PathBuf>) {
        self.back_button.set_visible(note.is_some());
        self.return_to.replace(note);
    }

    /// The transcript link in the open note: show the file read-only under
    /// Transcripts; `back_button` comes back here.
    fn open_transcript_from_note(&self, stem: &str) {
        let root = self.ctx.borrow().vault.root().to_path_buf();
        let path = notataka_core::transcribe::transcript_dir(&root).join(format!("{stem}.txt"));
        if !path.exists() {
            self.pill.error("Transcript file is missing");
            return;
        }
        let from = self.editor.path();
        if self.open_in(Location::Transcripts, &path) {
            self.set_return_to(Some(from));
        }
    }

    /// Preferences were saved: pick up the new provider.
    pub fn prefs_saved(&self) {
        self.ctx.borrow_mut().reload_ai();
        self.cleanup.refresh_raw();
    }

    /// Notes were trashed in the Library. If the open note is one of them,
    /// load another so nothing writes the old path back.
    pub fn forget(&self, gone: &[PathBuf]) {
        let open = self.editor.path();
        if !gone.contains(&open) {
            return;
        }
        self.cleanup.abandon_note(&open);
        self.editor.cancel_pending_save();
        self.load_another(None);
    }

    /// The open note is gone: load `preferred`, else the newest readable
    /// note, else a fresh one. It is what `Ctrl+L` in the Library shows.
    fn load_another(&self, preferred: Option<PathBuf>) {
        self.leave_read_only();
        let found = {
            let ctx = self.ctx.borrow();
            preferred
                .into_iter()
                .chain(newest_first(&ctx).into_iter().map(|n| n.path))
                .find_map(|p| read_note(&ctx, &p).map(|c| (p, c)))
        };
        match found {
            Some((path, content)) => {
                self.cleanup.prepare_note(&path);
                self.editor.set_note(path, true, &content);
            }
            None => {
                let note = self.ctx.borrow().vault.create_note().expect("create note");
                self.editor.set_note(note.path, false, "");
            }
        }
        self.show_folder();
    }

    /// Notes were moved elsewhere. Keep the editor on the open one.
    pub fn follow_moves(&self, moved: &[(PathBuf, PathBuf)]) {
        let open = self.editor.path();
        if let Some((_, to)) = moved.iter().find(|(from, _)| *from == open) {
            self.editor.replace_path(to.clone());
            self.show_folder();
            self.relink_open(to);
            self.cleanup.prepare_note(to);
        }
    }

    /// `move_note` rewrote the transcript link on disk; give the open buffer
    /// the same text so its next save does not write the old prefix back.
    fn relink_open(&self, dest: &Path) {
        if notataka_core::find_transcript_link(&self.editor.text()).is_none() {
            return;
        }
        let root = self.ctx.borrow().vault.root().to_path_buf();
        crate::editor::update_open_note(dest, |body| {
            notataka_core::relink_transcript(body, &root, dest)
        });
    }

    /// Trash the open note and go back to the Library, which offers Undo. In
    /// the trash: delete it forever, on the second press.
    fn trash_open(&self) {
        if self.in_trash() {
            if self.editor.delete_forever_pressed() {
                self.delete_forever_open();
            }
            return;
        }
        if self.read_only() {
            return;
        }
        let open = self.editor.path();
        // A note being recorded, transcribed, or cleaned up stays put.
        if crate::busy::is_busy(&open) {
            self.pill.notice(
                "Wait for the transcript or cleanup to finish before moving this note to trash",
            );
            return;
        }
        let title = notataka_core::title_from_markdown(&self.editor.text());
        self.cleanup.abandon_note(&open);
        // Write what was typed in the last moments first, so the trashed
        // note (and its Undo) has all of it, a brand-new note included.
        self.editor.flush_to_disk(&mut self.ctx.borrow_mut());
        let gone = [open.clone()];
        let next = next_after_trashing(&newest_first(&self.ctx.borrow()), &gone);
        let trashed = note_ops::trash_notes(
            &mut self.ctx.borrow_mut(),
            &notataka_core::pins_path(),
            &gone,
        );
        if trashed.is_empty() && open.exists() {
            self.pill.error("Could not move this note to trash");
            return;
        }
        self.load_another(next);
        crate::editor::forget_everywhere(&gone);
        if trashed.is_empty() {
            // Never written: there is nothing to undo.
            (self.hooks.leave)();
        } else {
            (self.hooks.trashed)(
                &notataka_core::trash_message(trashed.len(), &title),
                trashed,
            );
        }
    }

    /// the trash: put the open note back where it came from and keep it open.
    fn restore_open(&self) {
        let path = self.editor.path();
        let restored = {
            let ctx = self.ctx.borrow();
            notataka_core::restore_note(ctx.vault.root(), &path)
        };
        match restored {
            // No `replace_path` first: `leave_read_only` has dropped the
            // buffer, and `open_path` loads only a note it is not already
            // on. Pointing the empty buffer at the restored file would skip
            // the load, and the next keystroke would save over it.
            // The empty buffer is never written, so `open_path`'s save of
            // the old (trashed) path is a no-op.
            Ok(restored) => self.open_path(&restored),
            Err(err) => self
                .pill
                .error(&format!("Could not restore this note: {err}")),
        }
    }

    /// the trash: remove the open note for good and go back to the Library.
    fn delete_forever_open(&self) {
        self.editor.cancel_pending_save();
        if let Err(err) =
            notataka_core::delete_forever(self.ctx.borrow().vault.root(), &self.editor.path())
        {
            self.pill
                .error(&format!("Could not delete this note: {err}"));
            return;
        }
        self.load_another(None);
        (self.hooks.leave)();
    }

    /// Back to a live editor, before showing a note that is not in the trash
    /// or a transcript.
    fn leave_read_only(&self) {
        self.set_return_to(None);
        if self.read_only() {
            self.location.replace(Location::Top);
            self.show_hints();
            self.editor.clear_for_switch();
            self.editor.set_trash_mode(false);
            self.editor.set_view_only(false);
        }
    }

    /// Show `path` in the editor.
    pub fn open_path(&self, path: &Path) {
        if !path.exists() {
            return;
        }
        // Notataka edits with autosave and trashes into the vault, so it only
        // opens what lives in the vault: "Open with Notataka" on some
        // other text file must not start rewriting it.
        if !self.ctx.borrow().vault.is_in_vault(path) {
            crate::ramble::announce_failure(&outside_vault_message(
                path,
                self.ctx.borrow().vault.root(),
            ));
            return;
        }
        if self.read_only() || self.editor.path() != path {
            // Read the target before anything changes: a note that
            // cannot be read leaves the view as it was, read-only included.
            let Some(content) = self.read_or_say(path) else {
                return;
            };
            if !self.read_only() && !self.save_or_say() {
                return;
            }
            self.leave_read_only();
            self.cleanup.prepare_note(path);
            self.editor.set_note(path.to_path_buf(), true, &content);
        } else {
            // Already on it: show what the file holds now.
            self.set_return_to(None);
            self.editor.reload_if_changed();
        }
        self.show_folder();
        {
            let mut ctx = self.ctx.borrow_mut();
            ctx.update_recents(|r| r.touch(path));
        }
        self.focus_editor();
    }

    /// Pin or unpin the open note (up to three pins).
    fn toggle_pin(&self) {
        if self.read_only() {
            return;
        }
        let path = self.editor.path();
        // An unsaved note has no file to pin yet.
        if !path.exists() {
            let _ = self.editor.save_now(&mut self.ctx.borrow_mut());
        }
        if !path.exists() {
            self.pill
                .notice("Type something first: an empty note cannot be pinned");
            return;
        }
        let (message, changed) = note_ops::toggle_pin(&notataka_core::pins_path(), &path);
        if changed {
            self.pill.notice(&message);
        } else {
            self.pill.error(&message);
        }
        self.show_pin();
    }

    /// The window was shown or focused. `false` when the trashed note or
    /// transcript on screen is gone from disk: another note is loaded, and
    /// the caller shows the Library.
    pub fn refresh(&self) -> bool {
        self.show_pin();
        if !self.read_only() {
            // Changed by the CLI, a sync tool or another editor meanwhile.
            if self.editor.reload_if_changed() {
                self.cleanup.refresh_raw();
            }
            return true;
        }
        if self.editor.path().exists() {
            return true;
        }
        self.load_another(None);
        false
    }

    /// Save the open note. `false` when the write failed, which is also
    /// said on screen: Esc, Ctrl+L and closing the window stay put then, and
    /// a 16px save mark alone does not explain why.
    pub fn flush(&self) -> bool {
        self.save_or_say()
    }

    fn save_or_say(&self) -> bool {
        let saved = self.editor.save_now(&mut self.ctx.borrow_mut());
        match saved {
            Ok(_) => true,
            Err(err) => {
                self.pill.error(&format!("Could not save this note: {err}"));
                false
            }
        }
    }

    /// `read_note`, with the reason on screen when the note cannot be read.
    fn read_or_say(&self, path: &Path) -> Option<String> {
        let read = self.ctx.borrow().vault.read(path);
        match read {
            Ok(content) => Some(content),
            Err(err) => {
                self.pill.error(&format!("Could not open that note: {err}"));
                None
            }
        }
    }

    /// Compositor close must not drop a pending autosave; `false` (a failed
    /// write) keeps the window (and the buffer) so nothing is lost.
    pub fn save_for_close(&self) -> bool {
        if !self.flush() {
            return false;
        }
        self.cleanup.shutdown();
        // The window is going away: its editor takes no more job results.
        self.editor.retire();
        true
    }

    /// Window key controller, capture phase. The checks run in the order the
    /// separate controllers used to: move, cleanup, trash, find-Esc, chords.
    pub fn key_capture(&self, key: Key, state: ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let ctrl = state.contains(ModifierType::CONTROL_MASK);
        let shift = state.contains(ModifierType::SHIFT_MASK);
        if ctrl && shift && matches!(key, Key::M | Key::m) {
            self.open_mover();
            return Stop;
        }
        if ctrl && shift && matches!(key, Key::R | Key::r) {
            if self.in_trash() {
                self.restore_open();
            }
            return Stop;
        }
        // A trashed note or a stored transcript is never cleaned up.
        if crate::cleanup::is_cleanup_shortcut(key, state) && self.read_only() {
            return Stop;
        }
        if self.cleanup.handle_key(key, state) {
            return Stop;
        }
        if ctrl && shift && key == Key::BackSpace {
            self.trash_open();
            return Stop;
        }
        if key == Key::Escape && self.editor.close_find() {
            return Stop;
        }
        if !ctrl {
            return Proceed;
        }
        match (shift, key) {
            // The pill's Undo first; else the editor undoes typing.
            (false, Key::z | Key::Z) if self.pill.undo_by_key() => {}
            (false, Key::p | Key::P) => {
                let pins = notataka_core::Pins::load(&notataka_core::pins_path());
                match pins.next_after(&self.editor.path()).map(PathBuf::from) {
                    Some(next) => self.open_path(&next),
                    None => self
                        .pill
                        .notice("No pinned notes. Ctrl+Shift+P pins the open note"),
                }
            }
            (true, Key::P | Key::p) => self.toggle_pin(),
            _ => return Proceed,
        }
        Stop
    }

    /// Window key controller, bubble phase.
    pub fn key_bubble(&self, key: Key, state: ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let ctrl = state.contains(ModifierType::CONTROL_MASK);
        // Plain Ctrl+N only, as in the Library.
        let shift = state.contains(ModifierType::SHIFT_MASK);
        if ctrl && !shift && matches!(key, Key::n | Key::N) {
            self.new_note();
            return Stop;
        }
        if ctrl && matches!(key, Key::f | Key::F) {
            self.editor.open_find();
            return Stop;
        }
        // Bubble phase, so an open popover or the input method takes Esc first.
        if key == Key::Escape {
            (self.hooks.leave)();
            return Stop;
        }
        Proceed
    }
}

/// Every note in the vault, newest first.
fn newest_first(ctx: &Ctx) -> Vec<Note> {
    let mut notes = search(&ctx.vault, "").unwrap_or_default();
    notes.sort_by_key(|n| std::cmp::Reverse(n.modified));
    notes
}

/// Reads a note for the editor. `None` means "do not open this one":
/// the error is printed and the caller keeps or picks another note.
fn read_note(ctx: &Ctx, path: &Path) -> Option<String> {
    match ctx.vault.read(path) {
        Ok(content) => Some(content),
        Err(err) => {
            eprintln!("notataka: cannot open {}: {err}", path.display());
            None
        }
    }
}

/// Shown when a file outside the vault is handed to Notataka.
pub fn outside_vault_message(path: &Path, vault_root: &Path) -> String {
    format!(
        "{} is not in the vault ({}), so it was not opened",
        path.display(),
        vault_root.display()
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::gtk_test::with_gtk;

    struct Opened {
        view: NoteView,
        note: PathBuf,
        /// What the Library was asked to show an Undo for.
        trashed: Rc<Cell<usize>>,
        dir: tempfile::TempDir,
    }

    fn opened(text: &str) -> Opened {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("a.md");
        std::fs::write(&note, text).unwrap();
        std::fs::create_dir(dir.path().join("Work")).unwrap();
        let ctx = Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
        let trashed = Rc::new(Cell::new(0));
        let count = trashed.clone();
        let hooks = NoteHooks {
            leave: std::boxed::Box::new(|| {}),
            trashed: std::boxed::Box::new(move |_, notes| count.set(count.get() + notes.len())),
        };
        let view = NoteView::new(Rc::new(RefCell::new(ctx)), Some(&note), hooks);
        Opened {
            view,
            note,
            trashed,
            dir,
        }
    }

    fn ctrl(view: &NoteView, key: Key, shift: bool) -> glib::Propagation {
        let mut state = ModifierType::CONTROL_MASK;
        if shift {
            state |= ModifierType::SHIFT_MASK;
        }
        view.key_capture(key, state)
    }

    #[test]
    fn leaving_the_note_saves_it() {
        with_gtk(|| {
            let o = opened("# A\n");
            assert_eq!(o.view.open_note(), o.note);
            let buffer = o.view.editor_view().buffer();
            buffer.insert(&mut buffer.end_iter(), "beans");
            assert!(o.view.flush());
            assert_eq!(std::fs::read_to_string(&o.note).unwrap(), "# A\nbeans");
        });
    }

    #[test]
    fn trashing_the_open_note_keeps_its_last_words() {
        with_gtk(|| {
            let o = opened("# A\n");
            let buffer = o.view.editor_view().buffer();
            buffer.insert(&mut buffer.end_iter(), "beans");
            let _ = ctrl(&o.view, Key::BackSpace, true);
            assert!(!o.note.exists());
            assert_eq!(o.trashed.get(), 1);
            let trashed = notataka_core::find_trashed(o.dir.path(), &o.note).unwrap();
            assert_eq!(std::fs::read_to_string(trashed).unwrap(), "# A\nbeans");
        });
    }

    /// A move says so, and Ctrl+Z takes it back until
    /// something is typed.
    #[test]
    fn a_move_is_undone_by_key_until_something_is_typed() {
        with_gtk(|| {
            let o = opened("# A\n");
            let there = o.dir.path().join("Work/a.md");
            o.view.move_open(Some("Work".to_string()));
            assert!(there.exists() && !o.note.exists());
            assert_eq!(o.view.open_note(), there);
            let _ = ctrl(&o.view, Key::z, false);
            assert!(o.note.exists() && !there.exists());
            assert_eq!(o.view.open_note(), o.note);

            o.view.move_open(Some("Work".to_string()));
            o.view.editor_view().buffer().insert_at_cursor("x");
            let _ = ctrl(&o.view, Key::z, false);
            assert!(there.exists(), "Ctrl+Z is the editor's again");
        });
    }
}
