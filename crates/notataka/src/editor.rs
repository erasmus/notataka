use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk4::gdk::Key;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, EventControllerKey, Orientation, Overlay, PolicyType, PropagationPhase, ScrolledWindow,
    SearchBar, TextBuffer, TextView, WrapMode,
};
use notataka_core::{
    clipboard_url, has_content, smart_backspace, smart_backtick, smart_enter, smart_space,
    smart_tab, toggle_unordered_list, wrap_link, wrap_selection, Edit,
};

use crate::ctx::Ctx;
use crate::find::{find_next, find_prev, find_status};
use crate::pill::Pill;
use crate::pixel_loader::PixelLoader;
use crate::save_status::{
    after_edit, after_load, after_write, save_glyph, save_tooltip, SaveGlyph, SaveStatus, SAVE_ICON,
};

/// Called with a transcript's stem when its link is clicked.
type TranscriptHook = Rc<RefCell<Option<Rc<dyn Fn(String)>>>>;
/// A callback slot that is filled in after the editor is built.
type Hook = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// One live editor and the context it saves through.
type OpenEditor = (std::rc::Weak<Editor>, Rc<RefCell<Ctx>>);

pub struct Editor {
    pub root: gtk4::Box,
    pub view: TextView,
    find_bar: SearchBar,
    find_entry: gtk4::Entry,
    find_status: gtk4::Label,
    actions: gtk4::Box,
    on_delete: Hook,
    trash_button: gtk4::Button,
    trash_actions: gtk4::Box,
    overlay: Overlay,
    delete_forever_button: gtk4::Button,
    on_restore: Hook,
    on_delete_forever: Hook,
    /// A click on a transcript link; called with the transcript's stem.
    on_transcript_link: TranscriptHook,
    armed_at: Rc<Cell<Option<std::time::SystemTime>>>,
    /// The bin's own first press, where a press has no Undo (capture).
    trash_armed_at: Rc<Cell<Option<std::time::SystemTime>>>,
    /// A trashed note: read-only and never written.
    trash_mode: Rc<Cell<bool>>,
    /// A stored transcript: read-only, no save mark, no bin.
    view_only: Rc<Cell<bool>>,
    on_lock_changed: RefCell<Vec<Box<dyn Fn()>>>,
    /// Read-only while the note is recorded, transcribed, or cleaned up
    /// Job results still land and are written.
    locked: Cell<bool>,
    /// Messages about this note, and what it is locked for.
    pub pill: Pill,
    buffer: TextBuffer,
    file: NoteFile,
    loading: Rc<Cell<bool>>,
    debounce: Rc<RefCell<Option<glib::SourceId>>>,
    /// Its window closed. The registry asks this rather than wait for the
    /// drop, which a running callback can hold up.
    retired: Cell<bool>,
}

thread_local! {
    static OPEN_EDITORS: RefCell<Vec<OpenEditor>> =
        const { RefCell::new(Vec::new()) };
}

/// Track an editor so a background job (ramble transcribe) can update the
/// buffer of a note that is open, instead of only the file on disk. The
/// editor also re-reads its note whenever its view takes the focus.
pub fn register_open(editor: &Rc<Editor>, ctx: Rc<RefCell<Ctx>>) {
    OPEN_EDITORS.with(|list| {
        let mut list = list.borrow_mut();
        list.retain(|(w, _)| w.upgrade().is_some_and(|e| !e.retired.get()));
        list.push((Rc::downgrade(editor), ctx));
    });
    let focus = gtk4::EventControllerFocus::new();
    let weak = Rc::downgrade(editor);
    focus.connect_enter(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.reload_if_changed();
        }
    });
    editor.view.add_controller(focus);
}

/// Every editor whose window is still open, with the context it saves through.
fn live_editors() -> Vec<(Rc<Editor>, Rc<RefCell<Ctx>>)> {
    OPEN_EDITORS.with(|list| {
        list.borrow()
            .iter()
            .filter_map(|(w, ctx)| w.upgrade().map(|e| (e, ctx.clone())))
            .filter(|(e, _)| !e.retired.get())
            .collect()
    })
}

/// Rewrite the note at `path` with `f`: through every open editor showing it
/// (in place, so the caret and Ctrl+Z survive), else straight in the file.
/// `false` when there is no such note any more. When `f` or the file fails,
/// the note is left as it was.
pub fn land_into_note<E: From<std::io::Error>>(
    path: &Path,
    mut f: impl FnMut(&str) -> Result<String, E>,
) -> Result<bool, E> {
    let mut failed = None;
    let open = update_open_note(path, |body| {
        f(body).unwrap_or_else(|err| {
            failed.get_or_insert(err);
            body.to_string()
        })
    });
    if let Some(err) = failed {
        return Err(err);
    }
    if open > 0 {
        return Ok(true);
    }
    let body = match std::fs::read_to_string(path) {
        Ok(body) => body,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    notataka_core::vault::write_atomic(path, &f(&body)?)?;
    Ok(true)
}

/// Re-check every open editor against the busy registry.
pub fn refresh_locks() {
    for (editor, _) in live_editors() {
        editor.refresh_lock();
    }
}

thread_local! {
    /// `update_open_note` is changing a buffer; nobody is typing.
    static NOT_TYPED: Cell<bool> = const { Cell::new(false) };
}

/// Apply `f` to the buffer of every open editor showing `path`, then write it.
/// Returns how many editors were updated.
pub fn update_open_note(path: &Path, mut f: impl FnMut(&str) -> String) -> usize {
    let targets: Vec<_> = live_editors()
        .into_iter()
        .filter(|(e, _)| e.path() == path)
        .collect();
    let n = targets.len();
    let mut written: Option<String> = None;
    for (editor, ctx) in targets {
        // Start from the file when this buffer has no edits of its own: it
        // may have changed outside, or an editor before this one just wrote.
        editor.reload_if_changed();
        if written.as_deref() == Some(editor.text().as_str()) {
            continue;
        }
        let before = editor.text();
        let updated = f(&before);
        // In place, so the user's undo stack, caret, and scroll survive.
        let was = NOT_TYPED.replace(true);
        replace_span(
            &editor.buffer,
            &whole_buffer_edit(&before, updated.clone(), 0, 0),
        );
        NOT_TYPED.set(was);
        editor.cancel_pending_save();
        // A job result always lands: no outside-change check here.
        if let Err(err) = editor.write_unchecked(&mut ctx.borrow_mut(), &updated) {
            eprintln!("notataka: could not write updated note: {err}");
        }
        written = Some(updated);
    }
    n
}

/// Notes were trashed. Every other editor still showing one of them (a
/// capture window, say) is pointed at a fresh empty note, so its next save
/// or its close does not write the trashed note back into the vault.
pub fn forget_everywhere(gone: &[PathBuf]) {
    for (editor, ctx) in live_editors() {
        if !gone.contains(&editor.path()) {
            continue;
        }
        let fresh = ctx.borrow().vault.create_note();
        match fresh {
            Ok(note) => editor.set_note(note.path, false, ""),
            Err(err) => {
                eprintln!("notataka: could not detach an editor from a trashed note: {err}")
            }
        }
    }
}

/// Notes were moved. Every editor on an old path follows to the new one, so
/// none of them saves a duplicate at the old place.
pub fn follow_everywhere(moved: &[(PathBuf, PathBuf)]) {
    for (editor, _) in live_editors() {
        let open = editor.path();
        if let Some((_, to)) = moved.iter().find(|(from, _)| *from == open) {
            editor.replace_path(to.clone());
        }
    }
}

/// What a write must do about the file having changed since this editor last
/// loaded or wrote it.
#[derive(Debug, PartialEq, Eq)]
pub enum Outside {
    /// The file holds what the editor knows (or cannot be compared): write.
    Unchanged,
    /// The file changed and the buffer has no edits: take the file's text.
    Reload(String),
    /// The file changed and so did the buffer: keep both versions.
    Conflict(String),
}

/// `saved` is what the editor last loaded or wrote, `buffer` its text now,
/// `disk` what the file holds now (`None`: unreadable or gone).
pub fn outside_change(saved: Option<&str>, buffer: &str, disk: Option<&str>) -> Outside {
    let (Some(saved), Some(disk)) = (saved, disk) else {
        return Outside::Unchanged;
    };
    if disk == saved || disk == buffer {
        Outside::Unchanged
    } else if buffer == saved {
        Outside::Reload(disk.to_string())
    } else {
        Outside::Conflict(disk.to_string())
    }
}

pub fn conflict_message(title: &str) -> String {
    format!(
        "\u{201c}{title}\u{201d} changed outside Notataka while you were editing it. The other version is kept as a separate note in the same folder"
    )
}

/// The file changed under an edited buffer: the editor's text stays in the
/// note, and the text found on disk goes into a new note next to it. Nothing
/// is lost either way.
fn keep_other_version(ctx: &mut Ctx, path: &Path, disk: &str) -> std::io::Result<()> {
    let folder = notataka_core::folder_of(ctx.vault.root(), path);
    let copy = ctx.vault.create_note_in(folder.as_deref())?;
    ctx.vault.write_atomic(&copy.path, disk)?;
    // Long, and about where text went: it must not be gone in five seconds.
    crate::ramble::notify(&conflict_message(&notataka_core::title_from_markdown(disk)));
    Ok(())
}

/// The file behind a buffer, and the mark that shows how saving it went.
#[derive(Clone)]
struct NoteFile {
    path: Rc<RefCell<PathBuf>>,
    on_disk: Rc<Cell<bool>>,
    /// The text the file holds, as last loaded or written by this editor;
    /// `None` when unknown. Leaving an unedited note skips the write, so its
    /// modified time (and its place in the list) stays put.
    saved: Rc<RefCell<Option<String>>>,
    mark: gtk4::Stack,
    loader: PixelLoader,
}

/// What saving `text` comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveStep {
    /// Never written and still empty: it stays off the disk.
    NotYet,
    /// The file holds this already.
    UpToDate,
    Write,
}

fn save_step(saved: Option<&str>, text: &str, on_disk: bool) -> SaveStep {
    if !notataka_core::should_persist_note(text, on_disk) {
        SaveStep::NotYet
    } else if saved == Some(text) {
        SaveStep::UpToDate
    } else {
        SaveStep::Write
    }
}

impl NoteFile {
    fn step(&self, text: &str) -> SaveStep {
        save_step(self.saved.borrow().as_deref(), text, self.on_disk.get())
    }

    fn show(&self, status: SaveStatus) {
        apply_save_status(&self.mark, &self.loader, status);
    }

    /// The one write every save goes through. Before replacing an on-disk note
    /// it looks at the file: text that arrived from outside (the CLI, a sync
    /// tool, another editor) is never silently overwritten.
    fn write(&self, ctx: &mut Ctx, text: &str) -> std::io::Result<()> {
        let path = self.path.borrow().clone();
        let known = self.saved.borrow().clone();
        let disk = known
            .is_some()
            .then(|| std::fs::read_to_string(&path).ok())
            .flatten();
        let kept = match outside_change(known.as_deref(), text, disk.as_deref()) {
            Outside::Conflict(other) => keep_other_version(ctx, &path, &other),
            _ => Ok(()),
        };
        match kept {
            Ok(()) => self.write_unchecked(ctx, text),
            Err(err) => {
                self.show(after_write(false));
                Err(err)
            }
        }
    }

    /// For a job result (transcript, cleanup): it was built from this buffer
    /// a moment ago and always lands.
    fn write_unchecked(&self, ctx: &mut Ctx, text: &str) -> std::io::Result<()> {
        let path = self.path.borrow().clone();
        let written = ctx.vault.write_atomic(&path, text);
        self.show(after_write(written.is_ok()));
        written?;
        self.saved.replace(Some(text.to_string()));
        self.on_disk.set(true);
        ctx.update_recents(|r| r.touch(&path));
        Ok(())
    }
}

/// How long after the last keystroke a note is saved.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(400);

impl Editor {
    pub fn new(ctx: Rc<RefCell<Ctx>>, path: PathBuf, on_disk: bool, content: &str) -> Self {
        let buffer = TextBuffer::new(None);
        let view = TextView::builder()
            .buffer(&buffer)
            .wrap_mode(WrapMode::WordChar)
            .accepts_tab(true)
            .build();
        crate::md_style::install(&view);
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&view)
            .build();

        let find_entry = gtk4::Entry::builder()
            .placeholder_text("Find")
            .hexpand(true)
            .build();
        let find_bar = SearchBar::builder().show_close_button(true).build();
        let find_status = gtk4::Label::builder()
            .css_classes(["notataka-hint"])
            .width_chars(10)
            .xalign(0.0)
            .build();
        let find_row = gtk4::Box::new(Orientation::Horizontal, 10);
        find_row.append(&find_entry);
        find_row.append(&find_status);
        find_bar.set_child(Some(&find_row));
        find_bar.connect_entry(&find_entry);
        // No key capture widget: with one, GTK sends every key typed in
        // the note to this entry and opens Find instead of writing the note.

        // The floppy and the loader share one 16px box, so the floppy turns
        // into the loader and back without moving anything. It is a graphic,
        // not a button: nothing to hover or click.
        let save_loader = PixelLoader::new();
        let save_mark = gtk4::Stack::builder()
            .transition_type(gtk4::StackTransitionType::None)
            .css_classes(["notataka-save"])
            .valign(Align::Center)
            .build();
        save_mark.add_named(
            &gtk4::Image::builder()
                .icon_name(SAVE_ICON)
                .pixel_size(crate::icons::PIXEL_SIZE)
                .build(),
            Some("floppy"),
        );
        save_mark.add_named(&save_loader.area, Some("loader"));
        save_mark.set_can_target(false);
        let actions = gtk4::Box::new(Orientation::Horizontal, 2);
        actions.add_css_class("notataka-note-actions");
        actions.set_halign(Align::End);
        actions.set_valign(Align::Start);
        actions.set_margin_top(8);
        actions.set_margin_end(8);
        actions.append(&save_mark);
        let trash = gtk4::Button::builder()
            .icon_name(crate::icons::TRASH)
            .tooltip_text("Move to trash")
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon", "notataka-trash"])
            .halign(Align::End)
            .valign(Align::End)
            .margin_bottom(10)
            .margin_end(10)
            .build();
        let on_delete: Hook = Rc::new(RefCell::new(None));
        trash.connect_clicked({
            let on_delete = on_delete.clone();
            move |_| {
                if let Some(cb) = on_delete.borrow().as_ref().cloned() {
                    cb();
                }
            }
        });
        // A trashed note: Restore and Delete forever replace Save and Trash.
        let restore_button = gtk4::Button::builder()
            .icon_name(crate::icons::UNDO)
            .tooltip_text("Restore (Ctrl+Shift+R)")
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon"])
            .build();
        let delete_forever_button = gtk4::Button::builder()
            .icon_name(crate::icons::TRASH)
            .tooltip_text(crate::hint_bar::display(
                "Delete forever (Ctrl+Shift+BackSpace)",
            ))
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon", "notataka-delete-forever"])
            .build();
        let trash_actions = gtk4::Box::new(Orientation::Horizontal, 2);
        trash_actions.add_css_class("notataka-note-actions");
        trash_actions.set_halign(Align::End);
        trash_actions.set_valign(Align::Start);
        trash_actions.set_margin_top(8);
        trash_actions.set_margin_end(8);
        trash_actions.set_visible(false);
        trash_actions.append(&restore_button);
        trash_actions.append(&delete_forever_button);
        let on_restore: Hook = Rc::new(RefCell::new(None));
        let on_delete_forever: Hook = Rc::new(RefCell::new(None));
        restore_button.connect_clicked({
            let on_restore = on_restore.clone();
            move |_| {
                if let Some(cb) = on_restore.borrow().as_ref().cloned() {
                    cb();
                }
            }
        });
        delete_forever_button.connect_clicked({
            let on_delete_forever = on_delete_forever.clone();
            move |_| {
                if let Some(cb) = on_delete_forever.borrow().as_ref().cloned() {
                    cb();
                }
            }
        });

        let overlay = Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        overlay.set_child(Some(&scroll));
        overlay.add_overlay(&actions);
        overlay.add_overlay(&trash_actions);
        overlay.add_overlay(&trash);

        let pill = Pill::new();
        overlay.add_overlay(pill.widget());
        let root = gtk4::Box::new(Orientation::Vertical, 0);
        root.append(&find_bar);
        root.append(&overlay);

        let editor = Self {
            root,
            view,
            find_bar,
            find_entry,
            find_status,
            actions,
            on_delete,
            trash_button: trash,
            trash_actions,
            overlay,
            delete_forever_button,
            on_restore,
            on_delete_forever,
            on_transcript_link: Rc::new(RefCell::new(None)),
            armed_at: Rc::new(Cell::new(None)),
            trash_armed_at: Rc::new(Cell::new(None)),
            trash_mode: Rc::new(Cell::new(false)),
            view_only: Rc::new(Cell::new(false)),
            on_lock_changed: RefCell::new(Vec::new()),
            locked: Cell::new(false),
            pill,
            buffer: buffer.clone(),
            file: NoteFile {
                path: Rc::new(RefCell::new(path)),
                on_disk: Rc::new(Cell::new(on_disk)),
                saved: Rc::new(RefCell::new(on_disk.then(|| content.to_string()))),
                mark: save_mark,
                loader: save_loader,
            },
            loading: Rc::new(Cell::new(false)),
            debounce: Rc::new(RefCell::new(None)),
            retired: Cell::new(false),
        };
        editor.set_text(content);
        editor.file.show(after_load(on_disk));
        editor.bind_keys();
        bind_link_clicks(&editor.view, editor.on_transcript_link.clone());
        editor.bind_smart_typing();
        editor.bind_find();
        editor.bind_autosave(ctx.clone());
        editor
    }

    /// Put a small control at the top left of the note.
    pub fn add_corner_start(&self, widget: &impl IsA<gtk4::Widget>) {
        let widget = widget.as_ref();
        widget.set_halign(Align::Start);
        widget.set_valign(Align::Start);
        widget.set_margin_top(8);
        widget.set_margin_start(8);
        self.overlay.add_overlay(widget);
    }

    pub fn prepend_note_action(&self, widget: &impl IsA<gtk4::Widget>) {
        self.actions.prepend(widget);
    }

    pub fn set_on_delete(&self, f: impl Fn() + 'static) {
        *self.on_delete.borrow_mut() = Some(Rc::new(f));
    }

    pub fn set_on_restore(&self, f: impl Fn() + 'static) {
        *self.on_restore.borrow_mut() = Some(Rc::new(f));
    }

    pub fn set_on_delete_forever(&self, f: impl Fn() + 'static) {
        *self.on_delete_forever.borrow_mut() = Some(Rc::new(f));
    }

    fn apply_editable(&self) {
        let read_only = self.trash_mode.get() || self.locked.get() || self.view_only.get();
        self.view.set_editable(!read_only);
        self.view.set_cursor_visible(!read_only);
        self.file
            .mark
            .set_visible(!self.trash_mode.get() && !self.view_only.get());
        self.trash_button.set_sensitive(!self.locked.get());
    }

    /// Lock or unlock from the busy registry: the pill says why, typing and
    /// the bin are off until the job lands.
    pub fn refresh_lock(&self) {
        let kind = crate::busy::busy_kind(&self.path());
        self.locked.set(kind.is_some());
        self.pill.set_busy(kind.map(crate::busy::pill_text));
        self.apply_editable();
        for f in self.on_lock_changed.borrow().iter() {
            f();
        }
    }

    /// Called after every lock check (a job started or ended on this note).
    pub fn connect_lock_changed(&self, f: impl Fn() + 'static) {
        self.on_lock_changed.borrow_mut().push(Box::new(f));
    }

    /// Show Restore / Delete Forever instead of Save / the bin.
    /// While view-only, all three stay hidden whatever `on` is.
    pub fn set_trash_mode(&self, on: bool) {
        let view_only = self.view_only.get();
        self.actions.set_visible(!on && !view_only);
        self.trash_button.set_visible(!on && !view_only);
        self.trash_actions.set_visible(on && !view_only);
        self.trash_mode.set(on);
        self.apply_editable();
        if !on {
            self.disarm_delete_forever();
        }
    }

    /// Read-only with no corner controls: a stored transcript.
    pub fn set_view_only(&self, on: bool) {
        self.view_only.set(on);
        if on {
            self.actions.set_visible(false);
            self.trash_button.set_visible(false);
            self.trash_actions.set_visible(false);
        } else {
            self.set_trash_mode(self.trash_mode.get());
        }
        self.apply_editable();
    }

    /// One press arms (`Delete forever?` for 2 s); a second press inside the
    /// window returns true, meaning: delete now.
    pub fn delete_forever_pressed(&self) -> bool {
        let now = std::time::SystemTime::now();
        if notataka_core::delete_forever_press(self.armed_at.get(), now) {
            self.disarm_delete_forever();
            return true;
        }
        self.armed_at.set(Some(now));
        self.delete_forever_button.set_label("Delete forever?");
        self.delete_forever_button.add_css_class("notataka-armed");
        let armed_at = self.armed_at.clone();
        let button = self.delete_forever_button.clone();
        glib::timeout_add_local_once(notataka_core::DELETE_FOREVER_ARM_WINDOW, move || {
            if armed_at.get().is_some_and(|t| now == t) {
                armed_at.set(None);
                button.set_label("");
                button.set_icon_name(crate::icons::TRASH);
                button.remove_css_class("notataka-armed");
            }
        });
        false
    }

    /// For a bin with no Undo behind it (the capture window closes with the
    /// note): one press arms (`Move to trash?` for 2 s), a second press
    /// inside the window returns true. An empty note needs no second press.
    pub fn trash_pressed(&self) -> bool {
        let now = std::time::SystemTime::now();
        if self.text().trim().is_empty()
            || notataka_core::delete_forever_press(self.trash_armed_at.get(), now)
        {
            self.trash_armed_at.set(None);
            return true;
        }
        self.trash_armed_at.set(Some(now));
        self.trash_button.set_label("Move to trash?");
        self.trash_button.add_css_class("notataka-armed");
        let armed_at = self.trash_armed_at.clone();
        let button = self.trash_button.clone();
        glib::timeout_add_local_once(notataka_core::DELETE_FOREVER_ARM_WINDOW, move || {
            if armed_at.get().is_some_and(|t| now == t) {
                armed_at.set(None);
                button.set_label("");
                button.set_icon_name(crate::icons::TRASH);
                button.remove_css_class("notataka-armed");
            }
        });
        false
    }

    fn disarm_delete_forever(&self) {
        self.armed_at.set(None);
        self.delete_forever_button.set_label("");
        self.delete_forever_button
            .set_icon_name(crate::icons::TRASH);
        self.delete_forever_button
            .remove_css_class("notataka-armed");
    }

    pub fn text(&self) -> String {
        let start = self.buffer.start_iter();
        let end = self.buffer.end_iter();
        self.buffer.text(&start, &end, true).to_string()
    }

    pub fn path(&self) -> PathBuf {
        self.file.path.borrow().clone()
    }

    /// Write anything pending now (before the file is renamed under us).
    pub fn flush_to_disk(&self, ctx: &mut Ctx) {
        self.cancel_pending_save();
        if self.file.step(&self.text()) != SaveStep::NotYet {
            if let Err(err) = self.force_write(ctx) {
                eprintln!("notataka: could not flush before move: {err}");
            }
        }
    }

    /// A click on a transcript link (`.transcripts/<stem>.txt`) calls `f` with
    /// the stem instead of handing the link to the desktop. Unset (the capture
    /// window), such a click does nothing.
    pub fn set_on_transcript_link(&self, f: impl Fn(String) + 'static) {
        self.on_transcript_link.replace(Some(Rc::new(f)));
    }

    /// Follow a moved note: same buffer, new path.
    pub fn replace_path(&self, path: PathBuf) {
        self.file.path.replace(path);
        self.refresh_lock();
    }

    pub fn open_find(&self) {
        let already = self.find_bar.is_search_mode();
        self.find_bar.set_search_mode(true);
        self.find_entry.grab_focus();
        if already && !self.find_entry.text().is_empty() {
            jump_buffer(&self.view, &self.find_entry, &self.find_status, true);
        } else {
            self.find_entry.select_region(0, -1);
            show_find_status(&self.view, &self.find_entry, &self.find_status);
        }
    }

    pub fn close_find(&self) -> bool {
        if !self.find_bar.is_search_mode() {
            return false;
        }
        self.find_bar.set_search_mode(false);
        self.view.grab_focus();
        true
    }

    pub fn set_note(&self, path: PathBuf, on_disk: bool, content: &str) {
        self.cancel_pending_save();
        self.disarm_delete_forever();
        self.file.path.replace(path);
        self.file.on_disk.set(on_disk);
        self.file
            .saved
            .replace(on_disk.then(|| content.to_string()));
        self.set_text(content);
        self.find_bar.set_search_mode(false);
        self.file.show(after_load(on_disk));
        self.refresh_lock();
        crate::md_style::reset_fold(&self.view);
    }

    /// Drop the buffer without writing it: for leaving a trashed note or a
    /// note whose path is gone. The next `set_note` loads the real content.
    pub fn clear_for_switch(&self) {
        self.cancel_pending_save();
        self.set_text("");
        self.file.on_disk.set(false);
        self.file.saved.replace(None);
    }

    /// Writes are allowed everywhere but the trash view and a transcript. A
    /// locked note still takes the transcript or cleanup that is landing in it.
    fn writable(&self) -> bool {
        !self.trash_mode.get() && !self.view_only.get()
    }

    /// The text changed, other than by `update_open_note`.
    pub fn connect_text_changed(&self, f: impl Fn() + 'static) {
        self.buffer.connect_changed(move |_| {
            if !NOT_TYPED.get() {
                f();
            }
        });
    }

    pub fn on_disk(&self) -> bool {
        self.file.on_disk.get()
    }

    pub fn save_now(&self, ctx: &mut Ctx) -> std::io::Result<bool> {
        self.cancel_pending_save();
        if !self.writable() {
            return Ok(false);
        }
        // An unedited buffer first takes what the file holds now.
        self.reload_if_changed();
        let text = self.text();
        // A note that was never written stays unwritten while it is empty. One
        // that is on disk is written when emptied, as capture does.
        match self.file.step(&text) {
            SaveStep::NotYet => {
                self.file.show(after_edit(false));
                Ok(false)
            }
            // Nothing to write, and no visit to record either: opening a note
            // touches the recents (`open_path`). Doing it here marked a note
            // that was only loaded as a fallback as recently used.
            SaveStep::UpToDate => Ok(true),
            SaveStep::Write => self.file.write(ctx, &text).map(|()| true),
        }
    }

    /// Its window is closing: no job result, trash or move reaches it again.
    pub fn retire(&self) {
        self.cancel_pending_save();
        self.retired.set(true);
    }

    /// Take the file's text when it changed outside and this buffer has no
    /// edits of its own. Returns whether the buffer was replaced. An
    /// edited buffer is left alone: its next write keeps both versions.
    pub fn reload_if_changed(&self) -> bool {
        if !self.file.on_disk.get() || !self.writable() {
            return false;
        }
        let disk = std::fs::read_to_string(self.path()).ok();
        let change = outside_change(
            self.file.saved.borrow().as_deref(),
            &self.text(),
            disk.as_deref(),
        );
        let Outside::Reload(disk) = change else {
            return false;
        };
        let before = self.text();
        self.file.saved.replace(Some(disk.clone()));
        // In place, and not as an edit: the caret stays and nothing autosaves.
        self.loading.set(true);
        replace_span(&self.buffer, &whole_buffer_edit(&before, disk, 0, 0));
        self.loading.set(false);
        self.file.show(after_load(true));
        self.refresh_lock();
        true
    }

    pub fn force_write(&self, ctx: &mut Ctx) -> std::io::Result<()> {
        if !self.writable() {
            return Ok(());
        }
        self.cancel_pending_save();
        let text = self.text();
        self.file.write(ctx, &text)
    }

    fn write_unchecked(&self, ctx: &mut Ctx, text: &str) -> std::io::Result<()> {
        if !self.writable() {
            return Ok(());
        }
        self.file.write_unchecked(ctx, text)
    }

    fn set_text(&self, content: &str) {
        self.loading.set(true);
        self.buffer.set_text(content);
        self.loading.set(false);
    }

    /// Forget the autosave that is waiting; nothing is written.
    pub fn cancel_pending_save(&self) {
        if let Some(id) = self.debounce.borrow_mut().take() {
            id.remove();
        }
    }

    fn bind_find(&self) {
        // Weak, here and in every closure below that hangs off the widget it
        // uses: a strong clone is a cycle, and the editor is never freed.
        let view = self.view.downgrade();
        let status = self.find_status.clone();
        self.find_entry.connect_activate({
            let (view, status) = (view.clone(), status.clone());
            move |entry| {
                if let Some(view) = view.upgrade() {
                    jump_buffer(&view, entry, &status, true);
                }
            }
        });
        self.find_entry.connect_changed({
            let (view, status) = (view.clone(), status.clone());
            move |entry| {
                if let Some(view) = view.upgrade() {
                    show_find_status(&view, entry, &status);
                }
            }
        });

        let prev = EventControllerKey::new();
        let find_entry = self.find_entry.downgrade();
        prev.connect_key_pressed(move |_, key, _, state| {
            let shift = state.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
            let enter = key == Key::Return || key == Key::KP_Enter;
            if !(shift && enter) {
                return glib::Propagation::Proceed;
            }
            if let (Some(view), Some(entry)) = (view.upgrade(), find_entry.upgrade()) {
                jump_buffer(&view, &entry, &status, false);
            }
            glib::Propagation::Stop
        });
        self.find_entry.add_controller(prev);
    }

    fn bind_keys(&self) {
        let key = EventControllerKey::new();
        let view = self.view.downgrade();
        key.connect_key_pressed(move |_, keyval, _, state| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let buffer = view.buffer();
            let ctrl = state.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
            if !ctrl || !view.is_editable() {
                return glib::Propagation::Proceed;
            }
            let shift = state.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
            if !shift && matches!(keyval, Key::k | Key::K) {
                insert_link(&view);
                return glib::Propagation::Stop;
            }
            let (start_i, end_i) = bounds(&buffer);
            let start = start_i.offset() as usize;
            let end = end_i.offset() as usize;
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string();
            let (out, s, e) = if is_list_toggle(keyval, shift) {
                toggle_unordered_list(&text, start, end)
            } else {
                let marker = match keyval {
                    Key::b | Key::B => Some("**"),
                    Key::i | Key::I => Some("*"),
                    _ => None,
                };
                let Some(marker) = marker else {
                    return glib::Propagation::Proceed;
                };
                wrap_selection(&text, start, end, marker)
            };
            apply_edit(&buffer, &whole_buffer_edit(&text, out, s, e));
            glib::Propagation::Stop
        });
        self.view.add_controller(key);
    }

    /// Enter continues lists, `[]` + space makes a checkbox, Backspace after
    /// a marker removes it, backtick pairs itself and makes fences, Tab
    /// indents list items. Runs in the capture
    /// phase so it sees the key before the text view's own handling.
    fn bind_smart_typing(&self) {
        let key = EventControllerKey::new();
        key.set_propagation_phase(PropagationPhase::Capture);
        let view = self.view.downgrade();
        key.connect_key_pressed(move |_, keyval, _, state| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let buffer = view.buffer();
            let mods = gtk4::gdk::ModifierType::CONTROL_MASK
                | gtk4::gdk::ModifierType::ALT_MASK
                | gtk4::gdk::ModifierType::SUPER_MASK;
            // Smart typing edits the buffer directly, so it must honour a
            // read-only view (trash view, or a note that is being processed).
            if state.intersects(mods) || !view.is_editable() {
                return glib::Propagation::Proceed;
            }
            let shift = state.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
            let (start_i, end_i) = bounds(&buffer);
            let start = start_i.offset() as usize;
            let end = end_i.offset() as usize;
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string();
            let edit = match keyval {
                Key::Return | Key::KP_Enter if !shift && start == end => smart_enter(&text, start),
                Key::space if !shift && start == end => smart_space(&text, start),
                Key::BackSpace if !shift && start == end => smart_backspace(&text, start),
                Key::grave => smart_backtick(&text, start, end),
                Key::Tab => smart_tab(&text, start, end, false),
                Key::ISO_Left_Tab => smart_tab(&text, start, end, true),
                _ => None,
            };
            let Some(edit) = edit else {
                return glib::Propagation::Proceed;
            };
            apply_edit(&buffer, &edit);
            let mut caret = buffer.iter_at_mark(&buffer.get_insert());
            view.scroll_to_iter(&mut caret, 0.0, false, 0.0, 0.0);
            glib::Propagation::Stop
        });
        self.view.add_controller(key);
    }

    fn bind_autosave(&self, ctx: Rc<RefCell<Ctx>>) {
        let loading = self.loading.clone();
        let debounce = self.debounce.clone();
        let file = self.file.clone();
        let trash_mode = self.trash_mode.clone();
        let view_only = self.view_only.clone();
        self.buffer.connect_changed(move |buffer| {
            // The trash view and a transcript are never written, whatever
            // changed their buffer.
            if loading.get() || trash_mode.get() || view_only.get() {
                return;
            }
            if let Some(id) = debounce.borrow_mut().take() {
                id.remove();
            }
            let text_now = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string();
            file.show(after_edit(has_content(&text_now)));
            let (ctx, file, buffer) = (ctx.clone(), file.clone(), buffer.clone());
            let waiting = debounce.clone();
            let id = glib::timeout_add_local_once(AUTOSAVE_DELAY, move || {
                waiting.borrow_mut().take();
                let text = buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), true)
                    .to_string();
                match file.step(&text) {
                    SaveStep::NotYet => file.show(after_edit(false)),
                    // Edited back to what is on disk (typed, then undone).
                    SaveStep::UpToDate => file.show(after_write(true)),
                    SaveStep::Write => {
                        if let Err(err) = file.write(&mut ctx.borrow_mut(), &text) {
                            eprintln!("notataka: save failed: {err}");
                        }
                    }
                }
            });
            *debounce.borrow_mut() = Some(id);
        });
    }
}

fn apply_save_status(mark: &gtk4::Stack, loader: &PixelLoader, status: SaveStatus) {
    mark.set_tooltip_text(Some(save_tooltip(status)));
    mark.remove_css_class("notataka-save-idle");
    mark.remove_css_class("notataka-save-saved");
    mark.remove_css_class("notataka-save-error");
    let class = match save_glyph(status) {
        SaveGlyph::Loader => {
            mark.set_visible_child_name("loader");
            loader.start();
            return;
        }
        SaveGlyph::Idle => "notataka-save-idle",
        SaveGlyph::Saved => "notataka-save-saved",
        SaveGlyph::Error => "notataka-save-error",
    };
    loader.stop();
    mark.set_visible_child_name("floppy");
    mark.add_css_class(class);
}

fn show_find_status(view: &TextView, find_entry: &gtk4::Entry, status: &gtk4::Label) {
    let buffer = view.buffer();
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
    let selected = buffer
        .selection_bounds()
        .map(|(a, b)| (a.offset() as usize, b.offset() as usize));
    status.set_text(&find_status(&text, &find_entry.text(), selected));
}

fn jump_buffer(view: &TextView, find_entry: &gtk4::Entry, status: &gtk4::Label, forward: bool) {
    let buffer = view.buffer();
    let query = find_entry.text().to_string();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    let (from_next, from_prev) = match buffer.selection_bounds() {
        Some((a, b)) => (b.offset() as usize, a.offset() as usize),
        None => {
            let i = buffer.iter_at_mark(&buffer.get_insert()).offset() as usize;
            (i, i)
        }
    };
    let found = if forward {
        find_next(&text, &query, from_next)
    } else {
        find_prev(&text, &query, from_prev)
    };
    let Some((start, end)) = found else {
        show_find_status(view, find_entry, status);
        return;
    };
    let a = buffer.iter_at_offset(start as i32);
    let b = buffer.iter_at_offset(end as i32);
    buffer.select_range(&a, &b);
    view.scroll_to_iter(&mut a.clone(), 0.15, false, 0.0, 0.0);
    show_find_status(view, find_entry, status);
}

/// Apply one replacement as a single undoable user action and select the
/// range the edit asks for. Unlike `set_text`, this keeps undo history.
fn apply_edit(buffer: &TextBuffer, edit: &Edit) {
    replace_span(buffer, edit);
    let s = buffer.iter_at_offset(edit.select_start as i32);
    let e = buffer.iter_at_offset(edit.select_end as i32);
    buffer.select_range(&s, &e);
}

/// Replace `edit.start..edit.end` with `edit.text` inside one user action,
/// leaving the caret and selection where GTK's marks carry them.
fn replace_span(buffer: &TextBuffer, edit: &Edit) {
    buffer.begin_user_action();
    let mut a = buffer.iter_at_offset(edit.start as i32);
    let mut b = buffer.iter_at_offset(edit.end as i32);
    if edit.start != edit.end {
        buffer.delete(&mut a, &mut b);
    }
    if !edit.text.is_empty() {
        let mut at = buffer.iter_at_offset(edit.start as i32);
        buffer.insert(&mut at, &edit.text);
    }
    buffer.end_user_action();
}

/// Turn a whole-buffer rewrite into an [`Edit`] covering only the changed
/// middle, so undo records the small change rather than the full text.
fn whole_buffer_edit(before: &str, after: String, s: usize, e: usize) -> Edit {
    let a: Vec<char> = before.chars().collect();
    let b: Vec<char> = after.chars().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    Edit {
        start: prefix,
        end: a.len() - suffix,
        text: b[prefix..b.len() - suffix].iter().collect(),
        select_start: s,
        select_end: e,
    }
}

fn bounds(buffer: &TextBuffer) -> (gtk4::TextIter, gtk4::TextIter) {
    match buffer.selection_bounds() {
        Some(pair) => pair,
        None => {
            let insert = buffer.iter_at_mark(&buffer.get_insert());
            (insert, insert)
        }
    }
}

/// `Ctrl+K`: wrap the selection as a link (or insert `[]()`), filling the
/// target from the clipboard when it holds a single URL. The clipboard read
/// is async, so the selection is taken when the text arrives.
fn insert_link(view: &TextView) {
    let view = view.clone();
    let open_path = current_path_of(&view);
    let asked_for = open_path.as_ref().map(|p| p.borrow().clone());
    view.clipboard()
        .read_text_async(None::<&gio::Cancellable>, {
            let view = view.clone();
            move |clip| {
                // The note may have switched, locked, or gone to the trash view
                // while the clipboard answered.
                let now = open_path.as_ref().map(|p| p.borrow().clone());
                if !view.is_editable() || now != asked_for {
                    return;
                }
                let clip = clip.ok().flatten().map(|s| s.to_string());
                let url = clip.as_deref().and_then(clipboard_url);
                let buffer = view.buffer();
                let (start_i, end_i) = bounds(&buffer);
                let (start, end) = (start_i.offset() as usize, end_i.offset() as usize);
                let text = buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), true)
                    .to_string();
                let (out, s, e) = wrap_link(&text, start, end, url);
                apply_edit(&buffer, &whole_buffer_edit(&text, out, s, e));
            }
        });
}

/// The editor's live path cell for `view`, to notice a note switch.
fn current_path_of(view: &TextView) -> Option<Rc<RefCell<PathBuf>>> {
    OPEN_EDITORS.with(|list| {
        list.borrow()
            .iter()
            .filter_map(|(w, _)| w.upgrade())
            .find(|e| &e.view == view)
            .map(|e| e.file.path.clone())
    })
}

/// Links open with `Ctrl+click`, or a plain click when the caret was not
/// already inside that link (so a second click edits it). Hovering shows the
/// URL and a pointer cursor.
fn bind_link_clicks(view: &TextView, on_transcript: TranscriptHook) {
    // The note's links, found once per edit (on the first hover after it)
    // rather than on every pointer move.
    let cache: Rc<RefCell<Option<Vec<CharLink>>>> = Rc::new(RefCell::new(None));
    view.buffer().connect_changed({
        let cache = cache.clone();
        move |_| {
            cache.replace(None);
        }
    });
    let link_under = Rc::new(move |view: &TextView, x: f64, y: f64| {
        let (bx, by) =
            view.window_to_buffer_coords(gtk4::TextWindowType::Widget, x as i32, y as i32);
        // Hit-test only the links on the line under the pointer, character
        // by character. Not `iter_at_location`: on a `# ` title line GTK
        // 4.24 aborts the process inside it ("Byte index N is off the end
        // of the line"), so merely moving the pointer there killed Notataka.
        let (line_start, _) = view.line_at_y(by);
        let (top, height) = view.line_yrange(&line_start);
        if by < top || by >= top + height {
            return None;
        }
        let mut line_end = line_start;
        if !line_end.ends_line() {
            line_end.forward_to_line_end();
        }
        let (from, to) = (line_start.offset(), line_end.offset());
        let buffer = view.buffer();
        let mut cache = cache.borrow_mut();
        let links = cache.get_or_insert_with(|| char_links(&buffer));
        let link = links
            .iter()
            .filter(|l| l.start < to && l.end > from)
            .find(|l| {
                (l.start.max(from)..l.end.min(to)).any(|offset| {
                    let iter = buffer.iter_at_offset(offset);
                    if is_hidden(&iter) {
                        return false;
                    }
                    let rect = view.iter_location(&iter);
                    // A wrapped line has a row per rect; fall back to the
                    // whole line when GTK reports no height.
                    let (y, h) = if rect.height() > 0 {
                        (rect.y(), rect.height())
                    } else {
                        (top, height)
                    };
                    bx >= rect.x() && bx < rect.x() + rect.width() && by >= y && by < y + h
                })
            })?;
        let caret = buffer.cursor_position();
        let inside = caret >= link.start && caret <= link.end;
        Some((link.url.clone(), inside))
    });

    let click = gtk4::GestureClick::new();
    click.set_button(1);
    click.set_propagation_phase(PropagationPhase::Capture);
    let pending: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    click.connect_pressed({
        let pending = pending.clone();
        let link_under = link_under.clone();
        move |gesture, n_press, x, y| {
            pending.replace(None);
            let Some(view) = gesture.widget().and_downcast::<TextView>() else {
                return;
            };
            let ctrl = gesture
                .current_event_state()
                .contains(gtk4::gdk::ModifierType::CONTROL_MASK);
            if n_press != 1 {
                return;
            }
            if let Some((url, caret_inside)) = link_under(&view, x, y) {
                if ctrl || !caret_inside {
                    pending.replace(Some(url));
                }
            }
        }
    });
    click.connect_released({
        let pending = pending.clone();
        move |gesture, _, _, _| {
            let Some(url) = pending.take() else {
                return;
            };
            let Some(view) = gesture.widget().and_downcast::<TextView>() else {
                return;
            };
            // A drag that selected text is not a click on the link.
            if view.buffer().has_selection() {
                return;
            }
            if let Some(stem) = notataka_core::transcript_stem_from_url(&url) {
                let hook = on_transcript.borrow().clone();
                if let Some(open) = hook {
                    open(stem);
                }
                return;
            }
            let uri = match notataka_core::checked_url(&url) {
                Ok(uri) => uri,
                Err(reason) => {
                    crate::ramble::announce_failure(&reason);
                    return;
                }
            };
            if let Err(err) =
                gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
            {
                crate::ramble::announce_failure(&format!("Could not open the link: {err}"));
            }
        }
    });
    view.add_controller(click);

    view.set_has_tooltip(true);
    view.connect_query_tooltip({
        let link_under = link_under.clone();
        move |view, x, y, _keyboard, tooltip| match link_under(view, f64::from(x), f64::from(y)) {
            Some((url, _)) => {
                tooltip.set_text(Some(&url));
                true
            }
            None => false,
        }
    });
    // Only touch the cursor when the pointer crosses a link's edge.
    let over_link: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
    let motion = gtk4::EventControllerMotion::new();
    motion.connect_motion({
        let over_link = over_link.clone();
        move |motion, x, y| {
            let Some(view) = motion.widget().and_downcast::<TextView>() else {
                return;
            };
            let over = link_under(&view, x, y).is_some();
            if over_link.replace(Some(over)) != Some(over) {
                view.set_cursor_from_name(Some(if over { "pointer" } else { "text" }));
            }
        }
    });
    motion.connect_leave(move |_| over_link.set(None));
    view.add_controller(motion);
}

/// A link in character offsets, the units `TextIter` counts in.
struct CharLink {
    start: i32,
    end: i32,
    url: String,
}

fn char_links(buffer: &gtk4::TextBuffer) -> Vec<CharLink> {
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    notataka_core::links(&text)
        .into_iter()
        .map(|l| CharLink {
            start: notataka_core::byte_to_char(&text, l.start) as i32,
            end: notataka_core::byte_to_char(&text, l.end) as i32,
            url: l.url,
        })
        .collect()
}

/// Text the markdown styling hides (a tag with `invisible` set).
fn is_hidden(iter: &gtk4::TextIter) -> bool {
    iter.tags()
        .iter()
        .any(|tag| tag.is_invisible_set() && tag.is_invisible())
}

fn is_list_toggle(keyval: Key, shift: bool) -> bool {
    matches!(keyval, Key::asterisk | Key::KP_Multiply)
        || (shift && matches!(keyval, Key::_8 | Key::KP_8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gtk_test::{wait_until, with_gtk};

    /// An editor on `name`, registered as an open window's is.
    fn open(dir: &Path, name: &str) -> (Rc<Editor>, Rc<RefCell<Ctx>>, PathBuf) {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path).ok();
        let ctx = Ctx::for_tests(dir, &dir.join("recents.json"));
        let ctx = Rc::new(RefCell::new(ctx));
        let editor = Editor::new(
            ctx.clone(),
            path.clone(),
            text.is_some(),
            text.as_deref().unwrap_or_default(),
        );
        let editor = Rc::new(editor);
        register_open(&editor, ctx.clone());
        (editor, ctx, path)
    }

    #[test]
    fn typing_is_saved_a_moment_later_and_an_empty_new_note_is_not() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let (editor, _ctx, path) = open(dir.path(), "new.md");
            editor.buffer.insert_at_cursor("  ");
            assert!(wait_until(|| editor.debounce.borrow().is_none()));
            assert!(!path.exists(), "only white space");
            editor.buffer.insert_at_cursor("beans");
            assert!(!path.exists(), "not on every key");
            assert!(wait_until(|| path.exists()));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "  beans");
            assert!(editor.on_disk());
        });
    }

    /// Through the editor and not only its decision.
    #[test]
    fn an_autosave_over_a_file_changed_outside_keeps_both() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("a.md"), "old").unwrap();
            let (editor, ctx, path) = open(dir.path(), "a.md");
            std::fs::write(&path, "from outside").unwrap();
            editor.buffer.set_text("typed here");
            editor.save_now(&mut ctx.borrow_mut()).unwrap();
            let mut texts: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "md"))
                .map(|p| std::fs::read_to_string(p).unwrap())
                .collect();
            texts.sort();
            assert_eq!(texts.len(), 2);
            assert!(texts.iter().any(|t| t == "typed here"));
            assert!(texts.iter().any(|t| t.contains("from outside")));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "typed here");
        });
    }

    #[test]
    fn a_job_result_lands_in_the_buffer_the_file_or_nowhere() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            for name in ["open.md", "closed.md"] {
                std::fs::write(dir.path().join(name), "a").unwrap();
            }
            let (editor, _ctx, shown) = open(dir.path(), "open.md");
            let closed = dir.path().join("closed.md");
            let gone = dir.path().join("gone.md");
            let mut add = |body: &str| Ok::<_, std::io::Error>(format!("{body}b"));
            assert!(land_into_note(&shown, &mut add).unwrap());
            assert_eq!(editor.text(), "ab");
            assert_eq!(std::fs::read_to_string(&shown).unwrap(), "ab");
            assert!(land_into_note(&closed, &mut add).unwrap());
            assert_eq!(std::fs::read_to_string(&closed).unwrap(), "ab");
            assert!(!land_into_note(&gone, &mut add).unwrap());
            assert!(!gone.exists(), "a trashed note is not brought back");
            let fail = |_: &str| Err::<String, _>(std::io::Error::other("no"));
            assert!(land_into_note(&shown, fail).is_err());
            assert!(land_into_note(&closed, fail).is_err());
            assert_eq!(editor.text(), "ab");
        });
    }

    /// What a save does when the file changed since the editor read it.
    #[test]
    fn a_file_changed_outside_is_never_silently_overwritten() {
        // Nothing changed, or nothing to compare with.
        assert_eq!(
            outside_change(Some("a"), "a", Some("a")),
            Outside::Unchanged
        );
        assert_eq!(
            outside_change(Some("a"), "ab", Some("a")),
            Outside::Unchanged
        );
        assert_eq!(outside_change(None, "typed", Some("x")), Outside::Unchanged);
        assert_eq!(outside_change(Some("a"), "ab", None), Outside::Unchanged);
        // The CLI landed a transcript; the buffer still shows the old text.
        assert_eq!(
            outside_change(Some("failed"), "failed", Some("the words")),
            Outside::Reload("the words".into())
        );
        // Same, but the user typed in the meantime: both versions are kept.
        assert_eq!(
            outside_change(Some("failed"), "failed!", Some("the words")),
            Outside::Conflict("the words".into())
        );
        // The outside change is exactly what is about to be written.
        assert_eq!(
            outside_change(Some("a"), "same", Some("same")),
            Outside::Unchanged
        );
    }

    /// One rule for the Note view, autosave and capture.
    #[test]
    fn what_a_save_does_depends_on_the_text_and_the_file() {
        assert_eq!(save_step(None, "", false), SaveStep::NotYet);
        assert_eq!(save_step(None, " \n", false), SaveStep::NotYet);
        assert_eq!(save_step(None, "text", false), SaveStep::Write);
        // Emptied, and on disk: written.
        assert_eq!(save_step(Some("text"), "", true), SaveStep::Write);
        assert_eq!(save_step(Some("text"), "text!", true), SaveStep::Write);
        assert_eq!(save_step(Some("text"), "text", true), SaveStep::UpToDate);
        // What the file holds is not known.
        assert_eq!(save_step(None, "text", true), SaveStep::Write);
    }

    #[test]
    fn conflict_message_names_the_note() {
        let msg = conflict_message("Shopping");
        assert!(msg.contains("\u{201c}Shopping\u{201d}"), "{msg}");
        assert!(msg.contains("separate note"), "{msg}");
    }

    #[test]
    fn whole_buffer_edit_keeps_only_the_change() {
        let e = whole_buffer_edit("ab cd", "ab **cd** x".to_string(), 3, 9);
        assert_eq!((e.start, e.end), (3, 5));
        assert_eq!(e.text, "**cd** x");
        assert_eq!((e.select_start, e.select_end), (3, 9));
    }

    #[test]
    fn whole_buffer_edit_no_change() {
        let e = whole_buffer_edit("ab", "ab".to_string(), 1, 1);
        assert_eq!((e.start, e.end), (2, 2));
        assert_eq!(e.text, "");
    }

    #[test]
    fn whole_buffer_edit_utf8_insert_middle() {
        let e = whole_buffer_edit("café", "ca**fé".to_string(), 4, 4);
        assert_eq!((e.start, e.end), (2, 2));
        assert_eq!(e.text, "**");
    }
}
