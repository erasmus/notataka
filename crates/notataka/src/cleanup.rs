use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gtk4::gdk::{Key, ModifierType};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Box, Label, Orientation};
use notataka_core::{AiConfig, CleanupError, CleanupJob, UsableProvider};

use crate::ctx::Ctx;
use crate::editor::Editor;
use crate::jobs::{JobHold, Slot};
use crate::pixel_loader::PixelLoader;

/// The reprocessed note's path and its text from before.
type ReprocessedHook = Rc<dyn Fn(PathBuf, String)>;

pub fn is_cleanup_shortcut(key: Key, state: ModifierType) -> bool {
    if !matches!(key, Key::l | Key::L) {
        return false;
    }
    let mods = state
        & (ModifierType::CONTROL_MASK
            | ModifierType::SHIFT_MASK
            | ModifierType::ALT_MASK
            | ModifierType::SUPER_MASK
            | ModifierType::META_MASK);
    mods == ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK
}

pub fn cleanup_status_text() -> &'static str {
    "Cleaning up…"
}

pub fn cleanup_failed_text(msg: &str) -> String {
    format!("Cleanup failed: {msg}")
}

pub const CLEANUP_ICON: &str = crate::icons::CLEAN;

/// How the star beside the save mark shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Star {
    /// Nothing was dictated here, or a job holds the note.
    Hidden,
    /// A raw note whose transcript has landed.
    CleanUp,
    /// Cleaned up before: still there for the mouse, but dimmed.
    Again,
}

impl Star {
    pub fn for_note(body: &str, busy: bool) -> Self {
        if busy
            || body.contains(notataka_core::TRANSCRIBING_MARKER)
            || notataka_core::has_failed_transcript(body)
        {
            Star::Hidden
        } else if notataka_core::is_raw_note(body) {
            Star::CleanUp
        } else if notataka_core::is_processed_note(body) {
            Star::Again
        } else {
            Star::Hidden
        }
    }

    /// What comes out is up to the instruction, so that is all it says.
    pub fn tooltip(self) -> &'static str {
        match self {
            Star::Again => "Clean up again with your instruction (Ctrl+Shift+L)",
            _ => "Clean up with your instruction (Ctrl+Shift+L)",
        }
    }
}

fn refresh_raw_on(inner: &Inner) {
    let body = inner.editor.text();
    let busy = inner.job.borrow().is_some() || crate::busy::is_busy(&inner.editor.path());
    let star = Star::for_note(&body, busy);
    let show = star != Star::Hidden;
    inner.icon.set_visible(show);
    inner.icon.set_tooltip_text(Some(star.tooltip()));
    if star == Star::Again {
        inner.icon.add_css_class("notataka-dimmed");
    } else {
        inner.icon.remove_css_class("notataka-dimmed");
    }
    if let Ok(ctx) = inner.ctx.try_borrow() {
        inner.remote.set(ctx.ai.is_remote());
    }
    inner.cloud.set_visible(show && inner.remote.get());
}

fn show_busy_on(inner: &Inner, on: bool) {
    inner.status.area.set_visible(on);
    if on {
        inner.status.start();
    } else {
        inner.status.stop();
    }
}

#[derive(Clone)]
pub struct CleanupBar {
    pub root: Box,
    inner: Rc<Inner>,
}

/// A `CleanupBar` that does not keep its editor alive.
#[derive(Clone)]
pub struct WeakCleanupBar {
    root: glib::WeakRef<Box>,
    inner: std::rc::Weak<Inner>,
}

impl WeakCleanupBar {
    pub fn upgrade(&self) -> Option<CleanupBar> {
        Some(CleanupBar {
            root: self.root.upgrade()?,
            inner: self.inner.upgrade()?,
        })
    }
}

/// What a cleanup job answers with.
type Reply = Result<notataka_core::AgentReply, CleanupError>;

struct Inner {
    icon: gtk4::Button,
    status: PixelLoader,
    /// The cleanup this bar shows. Let go of when the note is left: the job
    /// then lands by itself.
    job: RefCell<Option<Slot<Cleanup>>>,
    ctx: Rc<RefCell<Ctx>>,
    editor: Rc<Editor>,
    cloud: gtk4::Image,
    confirm: Box,
    confirm_label: Label,
    confirm_check: gtk4::CheckButton,
    confirm_send: gtk4::Button,
    pending: RefCell<Option<AiConfig>>,
    /// `consent_target()`s the user said yes to in this window.
    confirmed_this_session: RefCell<std::collections::HashSet<String>>,
    last_shortcut: Cell<Option<Instant>>,
    popover: RefCell<Option<crate::provider_popover::ProviderPopover>>,
    /// Cached `ctx.ai.is_remote()`: refresh_raw_on runs inside the buffer's
    /// `changed` signal, where `ctx` may already be mutably borrowed.
    remote: Cell<bool>,
    /// Told when this bar's own job reprocessed a note: path, text before.
    reprocessed: RefCell<Option<ReprocessedHook>>,
}

/// A cleanup under way.
struct Cleanup {
    job: CleanupJob,
    /// Locks the note, and keeps the app running after its last window.
    #[allow(dead_code)]
    hold: JobHold,
    root: PathBuf,
    path: PathBuf,
    /// `AiConfig::describe()`, for the provenance line.
    describe: String,
}

thread_local! {
    /// Every running cleanup, shown in a bar or not, so that any of them can
    /// be cancelled by its note.
    static RUNNING: RefCell<Vec<std::rc::Weak<RefCell<Option<Cleanup>>>>> =
        const { RefCell::new(Vec::new()) };
}

impl Cleanup {
    fn start(root: PathBuf, path: PathBuf, ai: AiConfig, source: &notataka_core::Source) -> Self {
        let describe = ai.describe();
        Self {
            job: CleanupJob::start(ai, notataka_core::load_instruction(), source.for_model()),
            hold: JobHold::for_note(&path, crate::busy::Busy::CleaningUp),
            root,
            path,
            describe,
        }
    }

    /// Hand the reply to `done` when it is there.
    fn run(self, done: impl FnOnce(Cleanup, Reply) + 'static) -> Slot<Cleanup> {
        let slot = Rc::new(RefCell::new(Some(self)));
        RUNNING.with(|all| {
            let mut all = all.borrow_mut();
            all.retain(|job| job.strong_count() > 0);
            all.push(Rc::downgrade(&slot));
        });
        crate::jobs::poll(slot.clone(), |c| c.job.try_reap(), done);
        slot
    }

    fn land(&self, reply: Reply) -> Result<Option<String>, CleanupError> {
        land_reply(&self.root, &self.path, &reply?, &self.describe)
    }

    /// With no bar to show a failure in.
    fn land_alone(self, reply: Reply) {
        if let Err(err) = self.land(reply) {
            crate::ramble::announce_failure(&cleanup_failed_text(&err.to_string()));
        }
    }
}

/// Drop the job, and with it the lock on its note. The slot is free again
/// before the lock goes: editors look at it when told.
fn cancel(slot: &Slot<Cleanup>) {
    let cleanup = slot.borrow_mut().take();
    if let Some(cleanup) = cleanup {
        cleanup.job.cancel();
    }
}

/// Clean up a note nobody asked for by hand: after a ramble, when `auto` is on.
pub fn start_automatic(root: PathBuf, path: PathBuf, ai: AiConfig) {
    let Ok(body) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(source) = notataka_core::processing_source(&root, &path, &body) else {
        return;
    };
    Cleanup::start(root, path, ai, &source).run(Cleanup::land_alone);
}

impl CleanupBar {
    pub fn new(ctx: Rc<RefCell<Ctx>>, editor: Rc<Editor>) -> Self {
        let icon = gtk4::Button::builder()
            .icon_name(CLEANUP_ICON)
            .has_frame(false)
            .focus_on_click(false)
            .can_focus(false)
            .css_classes(["notataka-icon", "notataka-cleanup-icon"])
            .visible(false)
            .build();
        // The loader saving uses, not GTK's round spinner.
        let status = PixelLoader::new();
        status.area.add_css_class("notataka-cleaning");
        status.area.set_valign(Align::Center);
        status.area.set_tooltip_text(Some(cleanup_status_text()));
        status.area.set_visible(false);
        // A small cloud on the star when the default provider sends text off the machine.
        let cloud = gtk4::Image::from_icon_name(crate::icons::CLOUD);
        cloud.add_css_class("notataka-cloud");
        cloud.set_pixel_size(10);
        cloud.set_halign(Align::End);
        cloud.set_valign(Align::End);
        cloud.set_can_target(false);
        cloud.set_visible(false);
        let star = gtk4::Overlay::new();
        star.set_child(Some(&icon));
        star.add_overlay(&cloud);

        // One-time consent before a remote provider sees a transcript.
        let confirm_label = Label::builder()
            .css_classes(["notataka-hint"])
            .xalign(0.0)
            // On two lines rather than over the buttons on the left.
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(34)
            .build();
        let confirm_check = gtk4::CheckButton::with_label("Don't ask again");
        let send = gtk4::Button::with_label("Send");
        send.add_css_class("notataka-confirm-send");
        let cancel = gtk4::Button::with_label("Cancel");
        let confirm = Box::new(Orientation::Horizontal, 8);
        confirm.add_css_class("notataka-confirm");
        confirm.set_valign(Align::Center);
        confirm.set_visible(false);
        confirm.append(&confirm_label);
        confirm.append(&confirm_check);
        confirm.append(&cancel);
        confirm.append(&send);

        let root = Box::new(Orientation::Horizontal, 8);
        root.set_valign(Align::Center);
        root.append(&confirm);
        root.append(&star);
        root.append(&status.area);
        let inner = Rc::new(Inner {
            icon: icon.clone(),
            status,
            job: RefCell::new(None),
            ctx,
            editor,
            cloud,
            confirm: confirm.clone(),
            confirm_label,
            confirm_check,
            confirm_send: send.clone(),
            pending: RefCell::new(None),
            confirmed_this_session: RefCell::default(),
            last_shortcut: Cell::new(None),
            popover: RefCell::new(None),
            remote: Cell::new(false),
            reprocessed: RefCell::new(None),
        });
        let bar = Self { root, inner };
        // These closures hang off the bar's own widgets and the editor it
        // holds, so they must not keep the bar alive.
        let weak = bar.downgrade();
        icon.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(bar) = weak.upgrade() {
                    bar.start();
                }
            }
        });
        {
            // Right-click on the star: pick a provider for this note only.
            let gesture = gtk4::GestureClick::new();
            gesture.set_button(3);
            gesture.connect_pressed({
                let weak = weak.clone();
                move |_, _, _, _| {
                    if let Some(bar) = weak.upgrade() {
                        bar.open_picker();
                    }
                }
            });
            icon.add_controller(gesture);
        }
        {
            let popover = crate::provider_popover::ProviderPopover::new(&star, {
                let weak = weak.clone();
                move |pick| {
                    if let Some(bar) = weak.upgrade() {
                        let ai = bar.ai_for(&pick);
                        bar.start_with(ai);
                    }
                }
            });
            bar.inner.popover.replace(Some(popover));
        }
        send.connect_clicked({
            let weak = weak.clone();
            move |_| {
                let Some(bar) = weak.upgrade() else {
                    return;
                };
                let pending = bar.close_confirm();
                let Some(ai) = pending else {
                    return;
                };
                // Consent covers this provider and host only; "Don't ask
                // again" is offered, and stored, for the configured one.
                let target = ai.consent_target();
                let is_default = target == bar.inner.ctx.borrow().ai.consent_target();
                if is_default && bar.inner.confirm_check.is_active() {
                    bar.inner.ctx.borrow_mut().set_confirmed_remote();
                }
                bar.inner.confirmed_this_session.borrow_mut().insert(target);
                bar.launch(ai);
            }
        });
        cancel.connect_clicked({
            let weak = weak.clone();
            move |_| {
                let Some(bar) = weak.upgrade() else {
                    return;
                };
                bar.close_confirm();
            }
        });
        bar.inner.editor.connect_text_changed({
            let weak = weak.clone();
            move || {
                if let Some(bar) = weak.upgrade() {
                    bar.refresh_raw();
                }
            }
        });
        // The star is hidden while a job holds the note; show it again when
        // the lock lifts, not only on the next keystroke.
        bar.inner.editor.connect_lock_changed({
            let weak = weak.clone();
            move || {
                if let Some(bar) = weak.upgrade() {
                    bar.refresh_raw();
                }
            }
        });
        bar.refresh_raw();
        bar
    }

    pub fn downgrade(&self) -> WeakCleanupBar {
        WeakCleanupBar {
            root: self.root.downgrade(),
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Show the clean-up control only on a raw note whose transcript has landed.
    pub fn refresh_raw(&self) {
        refresh_raw_on(&self.inner);
    }

    /// Called after a reprocess landed from this bar's own job, with the note's
    /// text from before; the capture window leaves it unset.
    pub fn set_on_reprocessed(&self, f: impl Fn(PathBuf, String) + 'static) {
        self.inner.reprocessed.replace(Some(Rc::new(f)));
    }

    pub fn handle_key(&self, key: Key, state: ModifierType) -> bool {
        if key == Key::Escape && self.inner.confirm.is_visible() {
            self.close_confirm();
            return true;
        }
        if !is_cleanup_shortcut(key, state) {
            return false;
        }
        let now = Instant::now();
        let again = notataka_core::second_press_within(self.inner.last_shortcut.get(), now);
        self.inner.last_shortcut.set(Some(now));
        if again {
            // The first press started the default provider at most 2 s ago;
            // drop that job and let the person pick instead.
            self.cancel_running();
            self.close_confirm();
            self.open_picker();
        } else {
            self.start();
        }
        true
    }

    fn cancel_running(&self) {
        let slot = self.inner.job.borrow_mut().take();
        if let Some(slot) = slot {
            cancel(&slot);
        }
        self.set_busy(false);
        self.refresh_raw();
    }

    /// The default provider. A running job keeps the config it started with;
    /// preferences saved meanwhile apply to the next one.
    pub fn start(&self) {
        let ai = self.inner.ctx.borrow().ai.clone();
        self.start_with(ai);
    }

    pub fn start_with(&self, ai: AiConfig) {
        if self.inner.job.borrow().is_some() || crate::busy::is_busy(&self.inner.editor.path()) {
            return;
        }
        let confirmed = ai.confirmed_remote
            || self
                .inner
                .confirmed_this_session
                .borrow()
                .contains(&ai.consent_target());
        if ai.is_remote() && !confirmed {
            self.ask_confirm(ai);
            return;
        }
        self.launch(ai);
    }

    fn ask_confirm(&self, ai: AiConfig) {
        let label = ai.consent_label();
        self.inner
            .confirm_label
            .set_text(&format!("Send this transcript to {label}?"));
        self.inner.confirm_check.set_active(false);
        let is_default = ai.consent_target() == self.inner.ctx.borrow().ai.consent_target();
        self.inner.confirm_check.set_visible(is_default);
        self.inner.pending.replace(Some(ai));
        self.inner.confirm.set_visible(true);
        // Enter sends and Esc cancels. When idle: a provider picked in
        // the popover gives the focus back to the note as it closes.
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(bar) = weak.upgrade() {
                if bar.inner.confirm.is_visible() {
                    bar.inner.confirm_send.grab_focus();
                }
            }
        });
    }

    /// Take the question away, with the config it was about. The keyboard
    /// goes back to the note if it was in the question.
    fn close_confirm(&self) -> Option<AiConfig> {
        let confirm = &self.inner.confirm;
        let focus = confirm.root().and_then(|root| root.focus());
        if focus.is_some_and(|focus| focus.is_ancestor(confirm)) {
            self.inner.editor.view.grab_focus();
        }
        confirm.set_visible(false);
        self.inner.pending.borrow_mut().take()
    }

    fn launch(&self, ai: AiConfig) {
        let body = self.inner.editor.text();
        let path = self.inner.editor.path();
        let root = self.inner.ctx.borrow().vault.root().to_path_buf();
        let source = match notataka_core::processing_source(&root, &path, &body) {
            Ok(source) => source,
            Err(err) => {
                self.show_error(&err);
                return;
            }
        };
        let weak = self.downgrade();
        let slot = Cleanup::start(root, path, ai, &source).run(move |cleanup, reply| {
            match weak.upgrade() {
                Some(bar) if bar.is_showing(&cleanup.path) => bar.finish(cleanup, reply),
                _ => cleanup.land_alone(reply),
            }
        });
        self.inner.job.replace(Some(slot));
        self.set_busy(true);
        self.refresh_raw();
    }

    /// Whether the job that just ended is this bar's own, and not one it let
    /// go of: a locked note has one job at most.
    fn is_showing(&self, path: &Path) -> bool {
        self.inner.job.borrow().is_some() && self.inner.editor.path() == path
    }

    fn finish(&self, cleanup: Cleanup, reply: Reply) {
        self.inner.job.borrow_mut().take();
        self.set_busy(false);
        self.refresh_raw();
        match cleanup.land(reply) {
            Ok(before) => {
                let hook = self.inner.reprocessed.borrow().clone();
                if let (Some(before), Some(hook)) = (before, hook) {
                    hook(cleanup.path.clone(), before);
                }
            }
            Err(err) => self.show_error(&err),
        }
    }

    /// The configured default with one provider swapped in for this note.
    fn ai_for(&self, pick: &UsableProvider) -> AiConfig {
        self.inner
            .ctx
            .borrow()
            .ai
            .switched_to(pick.provider, pick.cli)
    }

    /// Opens once Ollama has answered or not; asking takes up to 300 ms, so
    /// it is done off the main thread.
    fn open_picker(&self) {
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let ollama_up = gtk4::gio::spawn_blocking(|| {
                notataka_core::ollama_reachable(
                    notataka_core::Provider::Ollama
                        .preset_endpoint()
                        .unwrap_or_default(),
                )
            })
            .await
            .unwrap_or(false);
            let Some(bar) = weak.upgrade() else {
                return;
            };
            let ai = bar.inner.ctx.borrow().ai.clone();
            let path = std::env::var_os("PATH").unwrap_or_default();
            let items = notataka_core::usable_providers(&ai, &path, ollama_up);
            if let Some(popover) = bar.inner.popover.borrow().as_ref() {
                popover.open(&items);
            };
        });
    }

    /// The note a cleanup is running for, if any.
    pub fn busy_path(&self) -> Option<PathBuf> {
        let job = self.inner.job.borrow();
        let cleanup = job.as_ref()?.borrow();
        cleanup.as_ref().map(|c| c.path.clone())
    }

    pub fn abandon_note(&self, note_path: &Path) {
        self.close_confirm();
        if self.busy_path().is_some_and(|path| path == note_path) {
            self.cancel_running();
        }
        cancel_for(note_path);
    }

    pub fn prepare_note(&self, next: &Path) {
        // A pending "Send?" belongs to the note it was asked for.
        self.close_confirm();
        if self.busy_path().is_some_and(|path| path != next) {
            self.detach();
        }
    }

    pub fn shutdown(&self) {
        self.detach();
    }

    /// Let the job land by itself.
    fn detach(&self) {
        self.inner.job.borrow_mut().take();
        self.set_busy(false);
        self.refresh_raw();
    }

    fn set_busy(&self, on: bool) {
        show_busy_on(&self.inner, on);
    }

    fn show_error(&self, err: &CleanupError) {
        crate::ramble::announce_failure(&cleanup_failed_text(&err.to_string()));
    }
}

/// Write the agent's reply into the note, if it is still there (trashed while
/// the agent was working: nothing to write). `Some(text before)` when the note
/// had been cleaned up before, for the Undo pill.
pub fn land_reply(
    root: &Path,
    path: &Path,
    reply: &notataka_core::AgentReply,
    describe: &str,
) -> Result<Option<String>, CleanupError> {
    let provenance = notataka_core::provenance_line(describe, chrono::Local::now());
    let mut before = None;
    crate::editor::land_into_note(path, |body| {
        let done = notataka_core::process_body(root, path, body, reply, &provenance)?;
        before.get_or_insert_with(|| done.reprocessed.then(|| body.to_string()));
        Ok::<_, CleanupError>(done.text)
    })?;
    Ok(before.flatten())
}

/// Cancel every cleanup of `note_path`.
fn cancel_for(note_path: &Path) {
    let slots: Vec<_> =
        RUNNING.with(|all| all.borrow().iter().filter_map(|j| j.upgrade()).collect());
    for slot in slots {
        let ours = slot.borrow().as_ref().is_some_and(|c| c.path == note_path);
        if ours {
            cancel(&slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctrl_shift() -> ModifierType {
        ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK
    }

    #[test]
    fn cleanup_shortcut_is_ctrl_shift_l() {
        assert!(is_cleanup_shortcut(Key::l, ctrl_shift()));
        assert!(is_cleanup_shortcut(Key::L, ctrl_shift()));
        assert!(!is_cleanup_shortcut(Key::l, ModifierType::CONTROL_MASK));
        assert!(!is_cleanup_shortcut(
            Key::l,
            ctrl_shift() | ModifierType::ALT_MASK
        ));
        assert!(!is_cleanup_shortcut(Key::r, ctrl_shift()));
    }

    #[test]
    fn the_star_shows_on_dictated_notes_and_dims_once_cleaned_up() {
        let raw = |words: &str| format!("# T\n\n## Transcript\n\nh\n\n{words}");
        assert_eq!(Star::for_note(&raw("words"), false), Star::CleanUp);
        assert_eq!(Star::for_note(&raw("words"), true), Star::Hidden);
        assert_eq!(Star::for_note(&raw("Transcribing…"), false), Star::Hidden);
        let failed = "Transcription failed: boom. Run `notataka transcribe /v/a.md` to retry.";
        assert_eq!(Star::for_note(&raw(failed), false), Star::Hidden);
        let processed = "# T\n\n<!-- cleanup: ollama 2026-09-20 10:00 -->\n## Summary\n\ns\n";
        assert_eq!(Star::for_note(processed, false), Star::Again);
        assert_eq!(Star::for_note(processed, true), Star::Hidden);
        assert_eq!(Star::for_note("# T\n\ntyping", false), Star::Hidden);
    }

    /// The question used to need the mouse.
    #[test]
    fn esc_answers_the_send_question_with_no() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let ctx = Ctx::for_tests(dir.path(), &dir.path().join("recents.json"));
            let ctx = Rc::new(RefCell::new(ctx));
            let note = dir.path().join("a.md");
            let editor = Rc::new(Editor::new(ctx.clone(), note, false, "words"));
            let bar = CleanupBar::new(ctx, editor);
            let esc = |bar: &CleanupBar| bar.handle_key(Key::Escape, ModifierType::empty());
            assert!(!esc(&bar), "Esc is not ours without the question");
            let remote = AiConfig {
                provider: "openai".into(),
                ..AiConfig::default()
            };
            bar.ask_confirm(remote);
            assert!(bar.inner.confirm.is_visible());
            assert!(esc(&bar));
            assert!(!bar.inner.confirm.is_visible());
            assert!(bar.inner.pending.borrow().is_none());
        });
    }

    /// A cleanup of `path` that answers when `go` is sent something.
    fn waiting_cleanup(path: &Path, go: std::sync::mpsc::Receiver<()>) -> Cleanup {
        let job = CleanupJob::start_with(
            AiConfig::default(),
            String::new(),
            String::new(),
            move |_, _, _| {
                let _ = go.recv();
                Ok("## Summary\n\nbeans\n".to_string())
            },
        );
        Cleanup {
            job,
            hold: JobHold::for_note(path, crate::busy::Busy::CleaningUp),
            root: path.parent().unwrap().to_path_buf(),
            path: path.to_path_buf(),
            describe: "ollama".to_string(),
        }
    }

    const RAW: &str = "# A\n\n## Transcript\n\n2026-12-25 10:00\n\nso the beans\n";

    #[test]
    fn a_cleanup_without_a_bar_lands_in_the_file_and_unlocks_it() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("a.md");
            std::fs::write(&note, RAW).unwrap();
            let (go, gate) = std::sync::mpsc::channel();
            waiting_cleanup(&note, gate).run(Cleanup::land_alone);
            assert!(crate::busy::is_busy(&note));
            go.send(()).unwrap();
            assert!(crate::gtk_test::wait_until(|| !crate::busy::is_busy(&note)));
            let text = std::fs::read_to_string(&note).unwrap();
            assert!(text.contains("## Summary\n\nbeans"), "{text}");
        });
    }

    /// The automatic cleanup after a ramble used to be out of reach: its
    /// reply landed whatever had been done with the note meanwhile.
    #[test]
    fn a_cleanup_without_a_bar_can_be_cancelled_by_its_note() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("a.md");
            std::fs::write(&note, RAW).unwrap();
            let (go, gate) = std::sync::mpsc::channel();
            let slot = waiting_cleanup(&note, gate).run(Cleanup::land_alone);
            cancel_for(&dir.path().join("other.md"));
            assert!(slot.borrow().is_some(), "another note's job is left alone");
            cancel_for(&note);
            assert!(!crate::busy::is_busy(&note));
            let _ = go.send(());
            assert!(crate::gtk_test::wait_until(|| Rc::strong_count(&slot) == 1));
            assert_eq!(std::fs::read_to_string(&note).unwrap(), RAW);
        });
    }
}
