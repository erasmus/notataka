//! The Notataka window: a stack with the Library page and the Note view.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib;
use gtk4::glib::prelude::ToVariant;
use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow};
use notataka_core::Location;

use crate::ctx::Ctx;
use crate::inbox::InboxWatch;
use crate::library_view::{Hooks, LibraryView, Open};
use crate::note_view::{NoteHooks, NoteView};
use crate::theme_apply;

pub const WINDOW_TITLE: &str = "Notataka";

const PAGE_LIBRARY: &str = "library";
const PAGE_NOTE: &str = "note";

struct Shell {
    app: Application,
    ctx: Rc<RefCell<Ctx>>,
    stack: gtk4::Stack,
    library: LibraryView,
    note: RefCell<Option<NoteView>>,
    inbox: RefCell<Option<Rc<InboxWatch>>>,
    /// For the Note view's hooks, made when it is first shown.
    me: std::rc::Weak<Shell>,
}

impl Shell {
    fn on_note_page(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some(PAGE_NOTE)
    }

    /// The Note view, built on first use. `open` is only read when it is
    /// built; the caller still calls `open_path` for it.
    fn note_view(&self, open: Option<&Path>) -> NoteView {
        if let Some(view) = self.note.borrow().as_ref() {
            return view.clone();
        }
        let hooks = NoteHooks {
            leave: std::boxed::Box::new({
                let weak = self.me.clone();
                move || {
                    if let Some(shell) = weak.upgrade() {
                        shell.show_library();
                    }
                }
            }),
            trashed: std::boxed::Box::new({
                let weak = self.me.clone();
                move |message, trashed| {
                    if let Some(shell) = weak.upgrade() {
                        shell.show_library();
                        shell.library.offer_undo(message, trashed);
                    }
                }
            }),
        };
        let view = NoteView::new(self.ctx.clone(), open, hooks);
        self.stack.add_named(&view.root, Some(PAGE_NOTE));
        self.note.replace(Some(view.clone()));
        view
    }

    fn show_note(&self) {
        let view = self.note_view(None);
        // When the trashed note it showed is gone, it holds another by now.
        let _ = view.refresh();
        self.stack.set_visible_child_name(PAGE_NOTE);
        view.focus_editor();
    }

    /// Back to the grid, with the open note's tile selected and focused when
    /// it is in the location shown. A failing write keeps the Note view, as
    /// it does when switching notes. Only a save: a running cleanup stays
    /// attached.
    fn show_library(&self) {
        let note = self.note.borrow().clone();
        let mut open = None;
        if let Some(view) = note {
            if !view.flush() {
                return;
            }
            open = Some(view.open_note());
        }
        self.library.refresh();
        self.stack.set_visible_child_name(PAGE_LIBRARY);
        if !open.is_some_and(|path| self.library.reveal(&path)) {
            self.library.focus();
        }
    }

    fn open(&self, request: Open) {
        // The stack is in the window by now, so the Note view is too once
        // `note_view` has added it, and the editor can take focus.
        match request {
            Open::Note(path) => self.note_view(Some(&path)).open_path(&path),
            Open::New(folder) => self.note_view(None).new_note_in(folder.as_deref()),
            Open::Trashed(path) => {
                self.note_view(None).open_in(Location::Trash, &path);
            }
            Open::Transcript(path) => {
                self.note_view(None).open_in(Location::Transcripts, &path);
            }
        }
        self.stack.set_visible_child_name(PAGE_NOTE);
        let note = self.note.borrow().clone();
        if let Some(view) = note {
            view.focus_editor();
        }
    }

    fn refresh_visible(&self) {
        if self.on_note_page() {
            let note = self.note.borrow().clone();
            if note.is_some_and(|view| !view.refresh()) {
                self.show_library();
            }
        } else {
            self.library.refresh();
        }
    }
}

/// A window activated this soon after it was built already has its notes.
const STARTUP: std::time::Duration = std::time::Duration::from_secs(2);

pub fn present(app: &Application, ctx: Rc<RefCell<Ctx>>) {
    present_path(app, ctx, None);
}

pub fn present_path(app: &Application, ctx: Rc<RefCell<Ctx>>, open: Option<&Path>) {
    if let Some(win) = app
        .windows()
        .into_iter()
        .find(|w| w.title().as_deref() == Some(WINDOW_TITLE))
    {
        if let Some(path) = open {
            let variant = path.to_string_lossy().as_ref().to_variant();
            let _ = win.activate_action("win.open-note", Some(&variant));
        }
        win.present();
        return;
    }
    let (window, shell) = build(app, ctx, open);
    window.present();
    if open.is_none() {
        shell.library.focus();
    }
    let inbox = shell.inbox.borrow().clone();
    if let Some(inbox) = inbox {
        inbox.scan();
    }
}

/// The window with everything wired, not shown yet.
fn build(
    app: &Application,
    ctx: Rc<RefCell<Ctx>>,
    open: Option<&Path>,
) -> (ApplicationWindow, Rc<Shell>) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title(WINDOW_TITLE)
        .default_width(920)
        .default_height(640)
        .build();
    window.add_css_class("notataka");
    theme_apply::apply(&window, &notataka_core::ThemeColors::load());

    // Not homogeneous: the Library header must never force the window wider
    // than the Note view needs, and the other way round.
    let stack = gtk4::Stack::builder()
        .transition_type(gtk4::StackTransitionType::None)
        .hhomogeneous(false)
        .vhomogeneous(false)
        .build();
    let shell = Rc::new_cyclic(|weak: &std::rc::Weak<Shell>| {
        let library = LibraryView::new(
            ctx.clone(),
            Hooks {
                open: std::boxed::Box::new({
                    let weak = weak.clone();
                    move |request| {
                        if let Some(shell) = weak.upgrade() {
                            shell.open(request);
                        }
                    }
                }),
                trashed: std::boxed::Box::new({
                    let weak = weak.clone();
                    move |gone| {
                        if let Some(shell) = weak.upgrade() {
                            let view = shell.note.borrow().clone();
                            if let Some(view) = view {
                                view.forget(gone);
                            }
                        }
                        // Capture windows on one of them, too.
                        crate::editor::forget_everywhere(gone);
                    }
                }),
                moved: std::boxed::Box::new({
                    let weak = weak.clone();
                    move |moved| {
                        if let Some(shell) = weak.upgrade() {
                            let view = shell.note.borrow().clone();
                            if let Some(view) = view {
                                view.follow_moves(moved);
                            }
                        }
                        crate::editor::follow_everywhere(moved);
                    }
                }),
            },
        );
        Shell {
            app: app.clone(),
            ctx: ctx.clone(),
            stack: stack.clone(),
            library,
            note: RefCell::new(None),
            inbox: RefCell::new(None),
            me: weak.clone(),
        }
    });
    stack.add_named(&shell.library.root, Some(PAGE_LIBRARY));
    window.set_child(Some(&stack));

    let inbox = InboxWatch::new(ctx.clone(), shell.library.inbox_hint.clone(), {
        let weak = Rc::downgrade(&shell);
        move || {
            if let Some(shell) = weak.upgrade() {
                shell.refresh_visible();
            }
        }
    });
    shell.inbox.replace(Some(inbox));

    let window_for_keys = window.downgrade();
    let capture = gtk4::EventControllerKey::new();
    capture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    capture.connect_key_pressed({
        let shell = shell.clone();
        move |_, key, _, state| {
            use gtk4::gdk::{Key, ModifierType};
            let Some(window) = window_for_keys.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let ctrl = state.contains(ModifierType::CONTROL_MASK);
            let shift = state.contains(ModifierType::SHIFT_MASK);
            // A chord acts on the window, not on the Library's preview.
            if ctrl && !shell.on_note_page() {
                shell.library.dismiss_preview();
            }
            if crate::keys::is_help_key(key, state) {
                let _ = gtk4::prelude::WidgetExt::activate_action(&window, "win.help", None);
                return glib::Propagation::Stop;
            }
            if ctrl && key == Key::comma {
                let _ = gtk4::prelude::WidgetExt::activate_action(&window, "win.prefs", None);
                return glib::Propagation::Stop;
            }
            if ctrl && !shift && matches!(key, Key::l | Key::L) {
                if shell.on_note_page() {
                    shell.show_library();
                } else {
                    shell.show_note();
                }
                return glib::Propagation::Stop;
            }
            if shell.on_note_page() && ctrl && shift && matches!(key, Key::F | Key::f) {
                shell.show_library();
                // Still on the note when it could not be saved.
                if !shell.on_note_page() {
                    shell.library.focus_search();
                }
                return glib::Propagation::Stop;
            }
            if shell.on_note_page() {
                let note = shell.note.borrow().clone();
                match note {
                    Some(view) => view.key_capture(key, state),
                    None => glib::Propagation::Proceed,
                }
            } else {
                shell.library.key_capture(key, state)
            }
        }
    });
    window.add_controller(capture);
    let bubble = gtk4::EventControllerKey::new();
    bubble.connect_key_pressed({
        let shell = shell.clone();
        move |_, key, _, state| {
            if shell.on_note_page() {
                let note = shell.note.borrow().clone();
                match note {
                    Some(view) => view.key_bubble(key, state),
                    None => glib::Propagation::Proceed,
                }
            } else {
                shell.library.key_bubble(key, state)
            }
        }
    });
    window.add_controller(bubble);

    let refresh = {
        let shell = shell.clone();
        move || {
            shell.refresh_visible();
            let inbox = shell.inbox.borrow().clone();
            if let Some(inbox) = inbox {
                inbox.scan();
            }
        }
    };
    // Startup reads the vault once, below, for the first paint. The first
    // activation that follows right after it would only read it again; any
    // later one (focus-in) refreshes.
    let started = std::time::Instant::now();
    let first_activation = Cell::new(true);
    window.connect_notify_local(Some("is-active"), move |w, _| {
        if !w.is_active() {
            return;
        }
        let just_started = first_activation.replace(false) && started.elapsed() < STARTUP;
        if !just_started {
            refresh();
        }
    });

    // Weak: GTK does not free a window's actions with the window.
    let weak = Rc::downgrade(&shell);
    let open_note = gio::SimpleAction::new("open-note", Some(glib::VariantTy::STRING));
    open_note.connect_activate({
        let weak = weak.clone();
        move |_, param| {
            if let (Some(shell), Some(s)) = (weak.upgrade(), param.and_then(|p| p.str())) {
                shell.open(Open::Note(PathBuf::from(s)));
            }
        }
    });
    window.add_action(&open_note);
    let show_library = gio::SimpleAction::new("show-library", None);
    show_library.connect_activate({
        let weak = weak.clone();
        move |_, _| {
            if let Some(shell) = weak.upgrade() {
                shell.show_library();
            }
        }
    });
    window.add_action(&show_library);
    let help = gio::SimpleAction::new("help", None);
    help.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                crate::keys::show(&window);
            }
        }
    });
    window.add_action(&help);
    let prefs = gio::SimpleAction::new("prefs", None);
    prefs.connect_activate({
        let (weak, window) = (weak.clone(), window.downgrade());
        move |_, _| {
            let (Some(shell), Some(window)) = (weak.upgrade(), window.upgrade()) else {
                return;
            };
            let weak = weak.clone();
            crate::prefs::open(&shell.app, &window, shell.ctx.clone(), move || {
                let Some(shell) = weak.upgrade() else { return };
                let note = shell.note.borrow().clone();
                match note {
                    Some(view) => view.prefs_saved(),
                    None => shell.ctx.borrow_mut().reload_ai(),
                }
            });
        }
    });
    window.add_action(&prefs);
    let export = gio::SimpleAction::new("export", None);
    export.connect_activate({
        let (weak, window) = (weak.clone(), window.downgrade());
        move |_, _| {
            if let (Some(shell), Some(window)) = (weak.upgrade(), window.upgrade()) {
                let root = shell.ctx.borrow().vault.root().to_path_buf();
                crate::export::run(&window, &shell.library, root);
            }
        }
    });
    window.add_action(&export);
    let about = gio::SimpleAction::new("about", None);
    about.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                crate::menu::show_about(&window);
            }
        }
    });
    window.add_action(&about);
    let show_note = gio::SimpleAction::new("show-note", None);
    show_note.connect_activate({
        let weak = weak.clone();
        move |_, _| {
            if let Some(shell) = weak.upgrade() {
                shell.show_note();
            }
        }
    });
    window.add_action(&show_note);

    // Compositor close must not drop a pending autosave; a failed write
    // keeps the window (and the buffer) so nothing is lost.
    window.connect_close_request({
        let shell = shell.clone();
        move |_| {
            let note = shell.note.borrow().clone();
            match note {
                Some(view) if !view.save_for_close() => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        }
    });

    // After `set_child`: opening a note ends by focusing the editor, which
    // only works once the view is in the window.
    match open {
        Some(path) => shell.open(Open::Note(path.to_path_buf())),
        None => {
            shell.library.refresh();
            stack.set_visible_child_name(PAGE_LIBRARY);
        }
    }
    (window, shell)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gtk_test::{settle, with_gtk};

    /// A closed window used to stay in memory with its editor.
    #[test]
    fn closing_the_window_frees_it_and_its_editor() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("a.md");
            std::fs::write(&note, "# A\n\nbody\n").unwrap();
            let ctx = Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
            let app = crate::gtk_test::app();
            let (window, shell) = build(&app, Rc::new(RefCell::new(ctx)), Some(&note));
            let gone_window = window.downgrade();
            let gone_shell = Rc::downgrade(&shell);
            let gone_view = shell.note_view(None).editor_view().downgrade();
            drop(shell);
            window.emit_by_name::<bool>("close-request", &[]);
            window.destroy();
            drop(window);
            settle();
            assert!(gone_window.upgrade().is_none(), "the window");
            assert!(gone_shell.upgrade().is_none(), "the shell");
            assert!(gone_view.upgrade().is_none(), "the editor's text view");
        });
    }

    #[test]
    fn closing_the_window_saves_what_was_just_typed() {
        with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("a.md");
            std::fs::write(&note, "# A\n").unwrap();
            let ctx = Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
            let app = crate::gtk_test::app();
            let (window, shell) = build(&app, Rc::new(RefCell::new(ctx)), Some(&note));
            let buffer = shell.note_view(None).editor_view().buffer();
            buffer.insert(&mut buffer.end_iter(), "beans");
            window.emit_by_name::<bool>("close-request", &[]);
            assert_eq!(std::fs::read_to_string(&note).unwrap(), "# A\nbeans");
            window.destroy();
        });
    }
}
