use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::gdk::Key;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Application, ApplicationWindow, Box, Button, DrawingArea, Label, Orientation};
use notataka_core::{
    close_action, discard_take, format_elapsed, land_transcript, ramble_esc, raw_note_body,
    record_available, set_transcript, transcribe_failed_text, transcript_header, wav_duration,
    wav_tail_level, CloseAction, EscAction, Recorder, RecordingTarget, StoppedRecording,
    TranscribeJob, Waveform, TRANSCRIBING_MARKER,
};

use crate::ctx::Ctx;
use crate::jobs::JobHold;
use crate::ramble::{announce, announce_failure, notify};

pub const TITLE: &str = "Notataka Ramble";
pub const WINDOW_SIZE: (i32, i32) = (560, 300);
pub const SAVED_MESSAGE: &str = "Ramble saved. Transcribing…";
pub const READY_MESSAGE: &str = "Transcript ready in Notataka";

pub fn failed_message(reason: &str) -> String {
    format!("Transcribe failed: {reason}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RambleState {
    Listening,
    EscArmed,
    Stopping,
    ToolsMissing,
    StartFailed,
}

pub fn state_text(state: RambleState) -> &'static str {
    match state {
        RambleState::Listening => "Listening",
        RambleState::EscArmed => "Press Esc again to discard",
        RambleState::Stopping => "Saving…",
        RambleState::ToolsMissing => "Recording tools missing",
        RambleState::StartFailed => "Could not start recording",
    }
}

pub fn copy_lines(tools_ok: bool) -> [&'static str; 2] {
    if tools_ok {
        [
            "Ramble. Speak for as long as you like.",
            "Press Super+R or Stop when you're done. Notataka transcribes in the background.",
        ]
    } else {
        ["Install voxtype and pipewire, then try again.", ""]
    }
}

thread_local! {
    static OPEN: RefCell<Option<RambleWindow>> = const { RefCell::new(None) };
    static BACKGROUND: Cell<usize> = const { Cell::new(0) };
}

/// A detached transcribe is in flight in this process. AI cleanup is not
/// counted: it is an HTTP call and must not block the next ramble.
pub fn any_transcribing() -> bool {
    BACKGROUND.with(|n| n.get() > 0)
}

pub fn open_window() -> Option<RambleWindow> {
    OPEN.with(|slot| slot.borrow().clone())
}

fn background_started() {
    BACKGROUND.with(|n| n.set(n.get() + 1));
}

fn background_ended() {
    BACKGROUND.with(|n| n.set(n.get().saturating_sub(1)));
}

#[derive(Clone)]
pub struct RambleWindow {
    inner: Rc<Inner>,
}

struct Inner {
    window: ApplicationWindow,
    ctx: Rc<RefCell<Ctx>>,
    state_label: Label,
    detail_label: Label,
    elapsed: Label,
    area: DrawingArea,
    stop: Button,
    recorder: RefCell<Recorder>,
    target: RefCell<Option<RecordingTarget>>,
    waveform: RefCell<Waveform>,
    state: Cell<RambleState>,
    esc_armed_at: Cell<Option<Instant>>,
    stopping_since: Cell<Option<Instant>>,
    /// Header written at record start (`<start time> · 0:00`); Stop keeps the time.
    start_header: RefCell<String>,
    tick: RefCell<Option<glib::SourceId>>,
    /// Idle-inhibit cookie held while recording (`[ramble] inhibit_idle`).
    idle_cookie: Cell<Option<u32>>,
    /// Locks the note in open editors while it records.
    recording_lock: RefCell<Option<crate::busy::BusyGuard>>,
}

pub fn present(app: &Application, ctx: Rc<RefCell<Ctx>>) {
    if let Some(open) = open_window() {
        open.inner.window.present();
        return;
    }
    let window = ApplicationWindow::builder()
        .application(app)
        .title(TITLE)
        .default_width(WINDOW_SIZE.0)
        .default_height(WINDOW_SIZE.1)
        .resizable(false)
        .build();
    window.add_css_class("notataka-ramble");
    crate::theme_apply::apply(&window, &notataka_core::ThemeColors::load());

    let tools_ok = record_available();
    let state_label = Label::builder()
        .css_classes(["notataka-ramble-state"])
        .halign(Align::End)
        .build();
    let brand = Label::builder()
        .label("Notataka")
        .css_classes(["notataka-ramble-brand"])
        .halign(Align::Start)
        .hexpand(true)
        .build();
    let header = Box::new(Orientation::Horizontal, 8);
    header.append(&brand);
    header.append(&state_label);

    let area = DrawingArea::builder()
        .content_height(96)
        .hexpand(true)
        .build();
    let elapsed = Label::builder()
        .css_classes(["notataka-meta", "notataka-ramble-elapsed"])
        .halign(Align::Start)
        .build();
    let [line1, line2] = copy_lines(tools_ok);
    let copy1 = Label::builder()
        .label(line1)
        .css_classes(["notataka-ramble-copy"])
        .halign(Align::Start)
        .wrap(true)
        .build();
    let copy2 = Label::builder()
        .label(line2)
        .css_classes(["notataka-hint", "notataka-ramble-copy"])
        .halign(Align::Start)
        .wrap(true)
        .build();
    let detail_label = Label::builder()
        .css_classes(["notataka-hint"])
        .halign(Align::Start)
        .wrap(true)
        .visible(false)
        .build();
    let stop = Button::builder()
        .label("Stop")
        .css_classes(["notataka-ramble-stop"])
        .halign(Align::End)
        .build();

    let root = Box::new(Orientation::Vertical, 10);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(20);
    root.set_margin_end(20);
    root.append(&header);
    root.append(&area);
    root.append(&elapsed);
    root.append(&copy1);
    root.append(&copy2);
    root.append(&detail_label);
    root.append(&stop);
    window.set_child(Some(&root));

    let inner = Rc::new(Inner {
        window: window.clone(),
        ctx,
        state_label,
        detail_label,
        elapsed,
        area: area.clone(),
        stop: stop.clone(),
        recorder: RefCell::new(Recorder::new()),
        target: RefCell::new(None),
        waveform: RefCell::new(Waveform::new()),
        state: Cell::new(RambleState::Listening),
        esc_armed_at: Cell::new(None),
        stopping_since: Cell::new(None),
        start_header: RefCell::new(String::new()),
        tick: RefCell::new(None),
        idle_cookie: Cell::new(None),
        recording_lock: RefCell::new(None),
    });
    // `OPEN` owns the take until the window closes. The closures below hang off
    // that window, so they only borrow it.
    let weak = Rc::downgrade(&inner);
    let rw = RambleWindow { inner };

    area.set_draw_func({
        let weak = weak.clone();
        move |_, cr, w, h| {
            if let Some(inner) = weak.upgrade() {
                draw_waveform(&inner, cr, w, h);
            }
        }
    });
    stop.connect_clicked({
        let weak = weak.clone();
        move |_| {
            if let Some(inner) = weak.upgrade() {
                RambleWindow { inner }.stop();
            }
        }
    });
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let weak = weak.clone();
        move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let rw = RambleWindow { inner };
            match key {
                Key::Escape => rw.on_escape(),
                Key::Return | Key::KP_Enter => rw.stop(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    });
    window.add_controller(keys);
    window.connect_close_request({
        let weak = weak.clone();
        move |_| {
            // Already closed and let go of by `close`.
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let rw = RambleWindow { inner };
            // A compositor close is a Stop; discard only comes from Esc, Esc.
            // While the take is being saved the close waits for finish().
            match close_action(rw.is_recording(), rw.is_stopping()) {
                CloseAction::Stop => {
                    rw.stop();
                    glib::Propagation::Stop
                }
                CloseAction::Ignore => glib::Propagation::Stop,
                CloseAction::Close => {
                    rw.stop_tick();
                    rw.release_idle();
                    rw.inner.recording_lock.borrow_mut().take();
                    OPEN.with(|slot| *slot.borrow_mut() = None);
                    glib::Propagation::Proceed
                }
            }
        }
    });

    OPEN.with(|slot| *slot.borrow_mut() = Some(rw.clone()));
    window.present();
    if tools_ok {
        rw.start();
    } else {
        rw.set_state(RambleState::ToolsMissing);
        stop.set_label("Close");
    }
}

impl RambleWindow {
    pub fn is_recording(&self) -> bool {
        self.inner.recorder.borrow().is_recording()
    }

    pub fn is_stopping(&self) -> bool {
        self.inner.stopping_since.get().is_some()
    }

    fn set_state(&self, state: RambleState) {
        self.inner.state.set(state);
        self.inner.state_label.set_text(state_text(state));
        let class = match state {
            RambleState::Listening => "notataka-ramble-live",
            RambleState::EscArmed => "notataka-ramble-armed",
            _ => "notataka-ramble-idle",
        };
        self.inner
            .state_label
            .set_css_classes(&["notataka-ramble-state", class]);
    }

    fn start(&self) {
        let inner = &self.inner;
        let (root, note) = {
            let ctx = inner.ctx.borrow();
            let note = match ctx.vault.create_note() {
                Ok(n) => n,
                Err(err) => {
                    drop(ctx);
                    self.fail_start(&err.to_string());
                    return;
                }
            };
            (ctx.vault.root().to_path_buf(), note)
        };
        let (title, timestamp) = notataka_core::ramble_placeholder_now();
        let header = transcript_header(&timestamp, Duration::ZERO);
        *inner.start_header.borrow_mut() = header.clone();
        let body = raw_note_body(&title, &header);
        let written = inner.ctx.borrow().vault.write_atomic(&note.path, &body);
        if let Err(err) = written {
            self.fail_start(&err.to_string());
            return;
        }
        {
            let mut ctx = inner.ctx.borrow_mut();
            ctx.update_recents(|r| r.touch(&note.path));
        }
        inner
            .recorder
            .borrow_mut()
            .set_unmute_mic(notataka_core::Config::load().ramble.unmute_mic);
        let started = inner.recorder.borrow_mut().start(&root, &note.path);
        match started {
            Ok(target) => {
                *inner.recording_lock.borrow_mut() = Some(crate::busy::BusyGuard::new(
                    &target.note_path,
                    crate::busy::Busy::Recording,
                ));
                *inner.target.borrow_mut() = Some(target);
                self.set_state(RambleState::Listening);
                self.ensure_tick();
                self.inhibit_idle();
            }
            Err(err) => {
                let _ = std::fs::remove_file(&note.path);
                let mut ctx = inner.ctx.borrow_mut();
                ctx.update_recents(|r| r.remove(&note.path));
                drop(ctx);
                self.fail_start(&err.to_string());
            }
        }
    }

    fn fail_start(&self, reason: &str) {
        self.stop_tick();
        self.set_state(RambleState::StartFailed);
        self.inner.detail_label.set_text(reason);
        self.inner.detail_label.set_visible(true);
        self.inner.stop.set_label("Close");
    }

    /// The take could not be stopped cleanly: keep the WAV and the note, mark the
    /// note with the retry line, say so, and close.
    fn fail_take(&self, reason: &str) {
        self.stop_tick();
        let _ = self.inner.recorder.borrow_mut().force_kill();
        let target = self.inner.target.borrow_mut().take();
        if let Some(target) = target {
            let root = self.inner.ctx.borrow().vault.root().to_path_buf();
            write_failure(&root, &target.note_path, "", reason);
        }
        announce_failure(&failed_message(reason));
        self.close();
    }

    pub fn stop(&self) {
        if !self.is_recording() {
            self.close();
            return;
        }
        if self.is_stopping() {
            return;
        }
        if let Err(err) = self.inner.recorder.borrow_mut().interrupt() {
            self.fail_take(&err.to_string());
            return;
        }
        self.inner.stopping_since.set(Some(Instant::now()));
        self.set_state(RambleState::Stopping);
        self.ensure_tick();
    }

    fn on_escape(&self) {
        match close_action(self.is_recording(), self.is_stopping()) {
            CloseAction::Ignore => return,
            CloseAction::Close => {
                self.close();
                return;
            }
            CloseAction::Stop => {}
        }
        let now = Instant::now();
        match ramble_esc(self.inner.esc_armed_at.get(), now) {
            EscAction::Arm => {
                self.inner.esc_armed_at.set(Some(now));
                self.set_state(RambleState::EscArmed);
            }
            EscAction::Discard => self.discard(),
        }
    }

    pub fn discard(&self) {
        let target = self.inner.target.borrow_mut().take();
        let _ = self.inner.recorder.borrow_mut().force_kill();
        self.stop_tick();
        if let Some(target) = target {
            remove_take(&self.inner.ctx, &target);
        }
        self.close();
    }

    /// Keep the screen from dimming and locking mid-take. On Wayland GTK
    /// holds a `zwp_idle_inhibitor_v1` on this window, which the compositor
    /// drops by itself if Notataka dies, so a crash never leaves the screen awake.
    fn inhibit_idle(&self) {
        if !notataka_core::Config::load().ramble.inhibit_idle
            || self.inner.idle_cookie.get().is_some()
        {
            return;
        }
        let window = &self.inner.window;
        let Some(app) = window.application() else {
            return;
        };
        let cookie = app.inhibit(
            Some(window),
            gtk4::ApplicationInhibitFlags::IDLE,
            Some("Recording a ramble"),
        );
        if cookie != 0 {
            self.inner.idle_cookie.set(Some(cookie));
        }
    }

    fn release_idle(&self) {
        if let Some(cookie) = self.inner.idle_cookie.take() {
            if let Some(app) = self.inner.window.application() {
                app.uninhibit(cookie);
            }
        }
    }

    fn close(&self) {
        self.stop_tick();
        self.release_idle();
        // After finish() has registered the transcription, so the lock never gaps.
        self.inner.recording_lock.borrow_mut().take();
        OPEN.with(|slot| *slot.borrow_mut() = None);
        self.inner.window.close();
    }

    fn ensure_tick(&self) {
        if self.inner.tick.borrow().is_some() {
            return;
        }
        let inner = self.inner.clone();
        let rw = self.clone();
        let id = glib::timeout_add_local(Duration::from_millis(20), move || rw.on_tick(&inner));
        *self.inner.tick.borrow_mut() = Some(id);
    }

    fn stop_tick(&self) {
        if let Some(id) = self.inner.tick.borrow_mut().take() {
            id.remove();
        }
    }

    fn on_tick(&self, inner: &Rc<Inner>) -> glib::ControlFlow {
        if inner.state.get() == RambleState::EscArmed {
            if let Some(t) = inner.esc_armed_at.get() {
                if ramble_esc(Some(t), Instant::now()) == EscAction::Arm {
                    inner.esc_armed_at.set(None);
                    self.set_state(RambleState::Listening);
                }
            }
        }
        let reap = inner.recorder.borrow_mut().try_reap();
        match reap {
            Ok(Some(stopped)) => {
                inner.tick.borrow_mut().take();
                inner.stopping_since.set(None);
                self.finish(stopped);
                glib::ControlFlow::Break
            }
            Ok(None) => {
                if let Some(since) = inner.stopping_since.get() {
                    if Instant::now().saturating_duration_since(since) >= Duration::from_secs(2) {
                        inner.tick.borrow_mut().take();
                        inner.stopping_since.set(None);
                        let killed = inner.recorder.borrow_mut().force_kill();
                        match killed {
                            Ok(Some(stopped)) => self.finish(stopped),
                            _ => self.fail_take("pw-record did not exit after SIGINT"),
                        }
                        return glib::ControlFlow::Break;
                    }
                    return glib::ControlFlow::Continue;
                }
                let elapsed = inner.recorder.borrow().elapsed();
                inner.elapsed.set_text(&format_elapsed(elapsed));
                let level = inner
                    .target
                    .borrow()
                    .as_ref()
                    .and_then(|t| wav_tail_level(&t.wav_path, 320))
                    .unwrap_or(0.0);
                inner
                    .waveform
                    .borrow_mut()
                    .push(notataka_core::db_scale(level));
                inner.area.queue_draw();
                glib::ControlFlow::Continue
            }
            Err(err) => {
                inner.tick.borrow_mut().take();
                self.fail_take(&err.to_string());
                glib::ControlFlow::Break
            }
        }
    }

    fn finish(&self, stopped: StoppedRecording) {
        let inner = &self.inner;
        inner.target.borrow_mut().take();
        if discard_take(stopped.ok, &stopped.message) {
            // Digitally silent: discard like Esc, Esc, and say why.
            announce(&stopped.message);
            remove_take(&inner.ctx, &stopped.target);
            self.close();
            return;
        }
        if !stopped.ok {
            // pw-record died mid-take: keep what was captured and go on.
            announce(&format!("Recording stopped early: {}", stopped.message));
        }
        let duration = wav_duration(&stopped.target.wav_path).unwrap_or_default();
        let header = notataka_core::stop_header(&inner.start_header.borrow(), duration);
        let root = inner.ctx.borrow().vault.root().to_path_buf();
        let landed = land_words(&root, &stopped.target.note_path, |body| {
            set_transcript(body, &header, TRANSCRIBING_MARKER)
        });
        if let Err(err) = landed {
            announce_failure(&format!(
                "Could not update the ramble note; the recording is kept: {err}"
            ));
        }
        announce(SAVED_MESSAGE);
        let ai = inner.ctx.borrow().ai.clone();
        start_background_transcribe(root, stopped.target, header, ai);
        self.close();
    }
}

fn remove_take(ctx: &Rc<RefCell<Ctx>>, target: &RecordingTarget) {
    let _ = std::fs::remove_file(&target.wav_path);
    let _ = std::fs::remove_file(&target.note_path);
    let mut ctx = ctx.borrow_mut();
    ctx.update_recents(|r| r.remove(&target.note_path));
}

fn draw_waveform(inner: &Rc<Inner>, cr: &gtk4::cairo::Context, w: i32, h: i32) {
    let wave = inner.waveform.borrow();
    let bars = wave.bars();
    let accent = inner.area.color();
    let (r, g, b) = (
        accent.red() as f64,
        accent.green() as f64,
        accent.blue() as f64,
    );
    let n = bars.len() as f64;
    let bar_w = w as f64 / n;
    let meter_h = 6.0;
    let wave_h = h as f64 - meter_h - 6.0;
    cr.set_source_rgba(r, g, b, 0.9);
    for (i, level) in bars.iter().enumerate() {
        let bh = (wave_h * (*level as f64)).max(2.0);
        let x = i as f64 * bar_w;
        cr.rectangle(x + bar_w * 0.2, (wave_h - bh) / 2.0, bar_w * 0.6, bh);
        let _ = cr.fill();
    }
    cr.set_source_rgba(r, g, b, 0.25);
    cr.rectangle(0.0, h as f64 - meter_h, w as f64, meter_h);
    let _ = cr.fill();
    cr.set_source_rgba(r, g, b, 1.0);
    cr.rectangle(
        0.0,
        h as f64 - meter_h,
        w as f64 * wave.peak() as f64,
        meter_h,
    );
    let _ = cr.fill();
}

struct Background {
    job: TranscribeJob,
    root: PathBuf,
    target: RecordingTarget,
    header: String,
    ai: notataka_core::AiConfig,
    _hold: JobHold,
}

pub(crate) fn start_background_transcribe(
    root: PathBuf,
    target: RecordingTarget,
    header: String,
    ai: notataka_core::AiConfig,
) {
    let job = match TranscribeJob::start(&root, &target.note_path, &target.wav_path) {
        Ok(job) => job,
        Err(err) => {
            write_failure(&root, &target.note_path, "", &err.to_string());
            announce_failure(&failed_message(&err.to_string()));
            return;
        }
    };
    background_started();
    let hold = JobHold::for_note(&target.note_path, crate::busy::Busy::Transcribing);
    let slot = Rc::new(RefCell::new(Some(Background {
        job,
        root,
        target,
        header,
        ai,
        _hold: hold,
    })));
    crate::jobs::poll(slot, |bg| bg.job.try_reap(), finish_transcribe);
}

fn finish_transcribe(bg: Background, result: notataka_core::TranscribeResult) {
    background_ended();
    let note = &bg.target.note_path;
    if !result.ok {
        write_failure(&bg.root, note, &result.text, &result.message);
        announce_failure(&failed_message(&result.message));
        return;
    }
    let spoken = !result.text.is_empty();
    let text = if spoken {
        result.text
    } else {
        "(nothing was said)".to_string()
    };
    match land_words(&bg.root, note, |body| {
        land_transcript(body, &bg.header, &text)
    }) {
        Ok(Landed::InNote) => {}
        // Trashed while transcribing: nothing to announce.
        Ok(Landed::InTrash | Landed::Nowhere) => return,
        Err(_) => {
            announce_failure(&failed_message("could not write the note"));
            return;
        }
    }
    announce(READY_MESSAGE);
    // Nothing spoken means nothing to summarise; the CLI path guards the same way.
    // A remote provider also needs the one-time consent first.
    if notataka_core::auto_cleanup_allowed(
        bg.ai.auto,
        spoken,
        bg.ai.is_remote(),
        bg.ai.confirmed_remote,
    ) {
        crate::cleanup::start_automatic(bg.root, bg.target.note_path, bg.ai);
    } else if bg.ai.auto && spoken {
        // Said out loud: otherwise automatic cleanup just never happens.
        notify(&format!(
            "Automatic cleanup is waiting for your OK: open the note and press the star once to allow sending transcripts to {}",
            bg.ai.consent_label()
        ));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Landed {
    InNote,
    InTrash,
    Nowhere,
}

/// Rewrite the ramble's note with `f`. One trashed meanwhile is rewritten in
/// the trash, so Undo brings the words back.
fn land_words(root: &Path, note: &Path, f: impl Fn(&str) -> String) -> std::io::Result<Landed> {
    let land =
        |path: &Path| crate::editor::land_into_note(path, |body| Ok::<_, std::io::Error>(f(body)));
    if land(note)? {
        return Ok(Landed::InNote);
    }
    match notataka_core::find_trashed(root, note) {
        Some(trashed) if land(&trashed)? => Ok(Landed::InTrash),
        _ => Ok(Landed::Nowhere),
    }
}

/// Replaces the marker with the words recognised before the failure, if any,
/// and the retry line.
fn write_failure(root: &Path, note_path: &Path, partial: &str, reason: &str) {
    let line = transcribe_failed_text(partial, reason, note_path);
    let landed = land_words(root, note_path, |body| {
        body.replace(TRANSCRIBING_MARKER, &line)
    });
    if let Err(err) = landed {
        eprintln!(
            "notataka: could not note the failure in {}: {err}",
            note_path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a ramble trashed while it was transcribed.
    #[test]
    fn words_follow_their_note_into_the_trash() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let vault = notataka_core::Vault::open(dir.path()).unwrap();
            let note = dir.path().join("a.md");
            std::fs::write(&note, format!("# A\n\n{TRANSCRIBING_MARKER}\n")).unwrap();
            let land = || {
                land_words(dir.path(), &note, |body| {
                    body.replace(TRANSCRIBING_MARKER, "beans")
                })
                .unwrap()
            };
            vault.trash(&note).unwrap();
            assert_eq!(land(), Landed::InTrash);
            assert!(!note.exists());
            let trashed = notataka_core::find_trashed(dir.path(), &note).unwrap();
            assert_eq!(std::fs::read_to_string(&trashed).unwrap(), "# A\n\nbeans\n");
            std::fs::remove_file(trashed).unwrap();
            assert_eq!(land(), Landed::Nowhere);
        });
    }
}
