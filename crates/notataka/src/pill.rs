//! The floating pills just above the key strip: "Moved to trash · Undo", plain
//! messages, failures, and the job a locked note is waiting for. Each rises
//! from behind the strip and sinks back; up to three messages stack, the
//! newest at the bottom.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box, Button, DrawingArea, EventControllerMotion, Image, Label, Orientation, Overlay,
    Revealer, RevealerTransitionType,
};
use notataka_core::UNDO_WINDOW;

use crate::pixel_loader::PixelLoader;

const SUNUP_MS: u32 = 220;
const SUNSET_MS: u32 = 450;
/// Between the pill and the key strip, and room for its shadow.
const GAP: i32 = 12;
/// Keeps the pills off the note's bin in the corner.
const SIDE: i32 = 52;
/// A longer message shortens, so it stays a pill and not a bar.
const MAX_CHARS: i32 = 64;
/// More messages than this would cover the page.
const MAX_PILLS: usize = 3;

type UndoHook = Rc<dyn Fn()>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Plain,
    Undo,
    Error,
}

/// Which message makes room for one more, oldest first in `shown`: a plain
/// one, else an Undo, and an error only when there is nothing else.
fn goes_first(shown: &[Kind]) -> Option<usize> {
    if shown.len() < MAX_PILLS {
        return None;
    }
    let oldest = |kind| shown.iter().position(|k| *k == kind);
    oldest(Kind::Plain).or(oldest(Kind::Undo)).or(Some(0))
}

/// The countdown line: the edges, one pixel thick, that it has covered after
/// `part` of its way clockwise from the top left corner. `(x, y, w, h)`.
fn countdown_edges(width: f64, height: f64, part: f64) -> [(f64, f64, f64, f64); 4] {
    let (across, down) = (width - 1.0, height - 1.0);
    let mut left = part.clamp(0.0, 1.0) * 2.0 * (across + down);
    let mut take = |edge: f64| {
        let run = left.min(edge);
        left -= run;
        run
    };
    let (top, right, bottom, up) = (take(across), take(down), take(across), take(down));
    [
        (0.0, 0.0, top, 1.0),
        (across, 0.0, 1.0, right),
        (width - bottom, down, bottom, 1.0),
        (0.0, height - up, 1.0, up),
    ]
}

/// How long a message has been up, not counting while the pointer held it.
#[derive(Default)]
struct Clock {
    before: Cell<Duration>,
    since: Cell<Option<Instant>>,
    /// The line is being redrawn every frame already.
    drawing: Cell<bool>,
}

impl Clock {
    fn elapsed(&self) -> Duration {
        self.before.get() + self.since.get().map_or(Duration::ZERO, |at| at.elapsed())
    }

    fn part(&self) -> f64 {
        self.elapsed().as_secs_f64() / UNDO_WINDOW.as_secs_f64()
    }

    fn run(&self) {
        if self.since.get().is_none() {
            self.since.set(Some(Instant::now()));
        }
    }

    fn pause(&self) {
        self.before.set(self.elapsed());
        self.since.set(None);
    }

    fn reset(&self) {
        self.before.set(Duration::ZERO);
        self.since.set(None);
    }
}

mod stack {
    use gtk4::glib;
    use gtk4::subclass::prelude::*;

    #[derive(Default)]
    pub struct PillStack;

    #[glib::object_subclass]
    impl ObjectSubclass for PillStack {
        const NAME: &'static str = "NotatakaPillStack";
        type Type = super::PillStack;
        type ParentType = gtk4::Box;
    }

    impl ObjectImpl for PillStack {}
    impl BoxImpl for PillStack {}

    impl WidgetImpl for PillStack {
        /// Only the pills take the pointer: what lies beside a narrow one is
        /// the page's.
        fn contains(&self, _x: f64, _y: f64) -> bool {
            false
        }
    }
}

glib::wrapper! {
    pub struct PillStack(ObjectSubclass<stack::PillStack>)
        @extends Box, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

/// One message on screen.
struct Message {
    kind: Kind,
    text: String,
    revealer: Revealer,
    /// "Ctrl+Z", on the pill the key would undo.
    key: Label,
    line: DrawingArea,
    clock: Rc<Clock>,
    timer: RefCell<Option<glib::SourceId>>,
    /// The action behind the Undo button.
    on_undo: RefCell<Option<UndoHook>>,
    /// Text was typed since the pill came up, so Ctrl+Z is for the text.
    typed_since: Cell<bool>,
}

impl Message {
    fn cancel_timer(&self) {
        if let Some(id) = self.timer.borrow_mut().take() {
            id.remove();
        }
    }
}

#[derive(Clone)]
pub struct Pill(Rc<Inner>);

pub struct WeakPill(Weak<Inner>);

impl WeakPill {
    pub fn upgrade(&self) -> Option<Pill> {
        self.0.upgrade().map(Pill)
    }
}

struct Inner {
    root: PillStack,
    /// Oldest first. A message that is sinking is no longer here.
    shown: RefCell<Vec<Rc<Message>>>,
    /// The job that locks the note, for as long as it runs.
    busy: Revealer,
    busy_label: Label,
    loader: PixelLoader,
    hover: EventControllerMotion,
}

thread_local! {
    static PILLS: RefCell<Vec<Weak<Inner>>> = const { RefCell::new(Vec::new()) };
}

/// Show `message` in the window that has the focus. `false` when there is
/// none, or when it would push out an Undo or an error.
pub fn say(message: &str, failure: bool) -> bool {
    let pill = PILLS.with(|all| {
        let mut all = all.borrow_mut();
        all.retain(|pill| pill.strong_count() > 0);
        all.iter()
            .filter_map(Weak::upgrade)
            .map(Pill)
            .find(Pill::is_in_front)
    });
    let Some(pill) = pill.filter(Pill::has_room) else {
        return false;
    };
    if failure {
        pill.error(message);
    } else {
        pill.notice(message);
    }
    true
}

fn text_label() -> Label {
    Label::builder()
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(MAX_CHARS)
        .xalign(0.0)
        .build()
}

/// A pill, the row for its contents, and its edge, drawn as far as `part`.
fn chip(part: impl Fn() -> f64 + 'static) -> (Revealer, Box, DrawingArea) {
    let row = Box::new(Orientation::Horizontal, 10);
    row.add_css_class("notataka-pill");
    let line = DrawingArea::builder()
        .can_target(false)
        .css_classes(["notataka-pill-line"])
        .build();
    line.set_draw_func(move |line, cr, width, height| {
        let color = line.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        // Without animations nothing runs around: the edge is just there.
        let part = if line.settings().is_gtk_enable_animations() {
            part()
        } else {
            1.0
        };
        for (x, y, w, h) in countdown_edges(f64::from(width), f64::from(height), part) {
            cr.rectangle(x, y, w, h);
        }
        let _ = cr.fill();
    });
    let framed = Overlay::builder()
        .child(&row)
        .halign(Align::Center)
        .margin_start(GAP)
        .margin_end(GAP)
        .margin_bottom(GAP)
        .build();
    framed.add_overlay(&line);
    let revealer = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideUp)
        .reveal_child(false)
        .halign(Align::Center)
        .child(&framed)
        .build();
    (revealer, row, line)
}

fn sunup(revealer: &Revealer) {
    revealer.set_transition_duration(SUNUP_MS);
    revealer.remove_css_class("notataka-pill-setting");
    revealer.set_reveal_child(true);
}

fn sunset(revealer: &Revealer) {
    revealer.set_transition_duration(SUNSET_MS);
    revealer.add_css_class("notataka-pill-setting");
    revealer.set_reveal_child(false);
}

impl Pill {
    pub fn new() -> Self {
        let loader = PixelLoader::new();
        loader.area.set_valign(Align::Center);
        let busy_label = text_label();
        let (busy, row, _) = chip(|| 1.0);
        row.append(&loader.area);
        row.append(&busy_label);

        let root: PillStack = glib::Object::new();
        root.set_orientation(Orientation::Vertical);
        root.set_halign(Align::Center);
        root.set_valign(Align::End);
        root.set_margin_start(SIDE - GAP);
        root.set_margin_end(SIDE - GAP);
        root.append(&busy);
        let hover = EventControllerMotion::new();
        root.add_controller(hover.clone());

        let pill = Self(Rc::new(Inner {
            root,
            shown: RefCell::new(Vec::new()),
            busy,
            busy_label,
            loader,
            hover,
        }));
        // Somebody is reading, or on the way to Undo: nothing moves. Weak:
        // the pill holds these widgets.
        let weak = Rc::downgrade(&pill.0);
        pill.0.hover.connect_enter(move |_, _, _| {
            if let Some(pill) = weak.upgrade().map(Pill) {
                pill.hold();
            }
        });
        let weak = Rc::downgrade(&pill.0);
        pill.0.hover.connect_leave(move |_| {
            if let Some(pill) = weak.upgrade().map(Pill) {
                pill.resume();
            }
        });
        let weak = Rc::downgrade(&pill.0);
        pill.0.root.connect_unmap(move |_| {
            if let Some(pill) = weak.upgrade().map(Pill) {
                pill.resume();
            }
        });
        PILLS.with(|all| all.borrow_mut().push(Rc::downgrade(&pill.0)));
        pill
    }

    /// For a hook that the pill itself holds.
    pub fn downgrade(&self) -> WeakPill {
        WeakPill(Rc::downgrade(&self.0))
    }

    /// An overlay child; it sits at the bottom centre.
    pub fn widget(&self) -> &PillStack {
        &self.0.root
    }

    /// Shows `message` with an Undo button. `on_undo` runs at most once and
    /// only if Undo is asked for before the pill is gone.
    pub fn show(&self, message: &str, on_undo: impl Fn() + 'static) {
        self.present(message, Kind::Undo, Some(Rc::new(on_undo)));
    }

    /// A plain message, gone after the same time.
    pub fn notice(&self, message: &str) {
        self.present(message, Kind::Plain, None);
    }

    /// Something did not work.
    pub fn error(&self, message: &str) {
        self.present(message, Kind::Error, None);
    }

    fn present(&self, text: &str, kind: Kind, on_undo: Option<UndoHook>) {
        let newest = self.0.shown.borrow().last().cloned();
        // Said again: the same pill, for another five seconds.
        if let Some(same) =
            newest.filter(|m| kind != Kind::Undo && m.kind == kind && m.text == text)
        {
            self.start(&same);
            return;
        }
        let kinds: Vec<Kind> = self.0.shown.borrow().iter().map(|m| m.kind).collect();
        if let Some(at) = goes_first(&kinds) {
            let old = self.0.shown.borrow()[at].clone();
            self.sink(&old);
        }
        let message = self.build(text, kind, on_undo);
        message
            .revealer
            .insert_before(&self.0.root, Some(&self.0.busy));
        self.0.shown.borrow_mut().push(message.clone());
        self.mark_key();
        sunup(&message.revealer);
        self.start(&message);
    }

    fn build(&self, text: &str, kind: Kind, on_undo: Option<UndoHook>) -> Rc<Message> {
        let clock = Rc::new(Clock::default());
        let (revealer, row, line) = chip({
            let clock = clock.clone();
            move || clock.part()
        });
        let icon = match kind {
            Kind::Plain => None,
            Kind::Undo => Some(crate::icons::CHECK),
            Kind::Error => Some(crate::icons::WARNING),
        };
        if let Some(name) = icon {
            let icon = Image::builder()
                .icon_name(name)
                .pixel_size(crate::icons::PIXEL_SIZE)
                .css_classes(["notataka-pill-icon"])
                .build();
            if kind == Kind::Error {
                icon.add_css_class("notataka-pill-error");
            }
            row.append(&icon);
        }
        let label = text_label();
        label.set_text(text);
        if kind == Kind::Error {
            // A provider's error can be longer than the window.
            label.set_tooltip_text(Some(text));
        }
        row.append(&label);
        let key = Label::builder()
            .label("Ctrl+Z")
            .css_classes(["notataka-pill-key"])
            .visible(false)
            .build();
        let message = Rc::new(Message {
            kind,
            text: text.to_string(),
            revealer,
            key: key.clone(),
            line,
            clock,
            timer: RefCell::new(None),
            on_undo: RefCell::new(on_undo),
            typed_since: Cell::new(false),
        });
        if kind == Kind::Undo {
            let undo = Button::builder()
                .label("Undo")
                .has_frame(false)
                .focus_on_click(false)
                .valign(Align::Center)
                .css_classes(["notataka-pill-undo"])
                .build();
            let pill = Rc::downgrade(&self.0);
            let weak = Rc::downgrade(&message);
            undo.connect_clicked(move |_| {
                if let (Some(pill), Some(message)) = (pill.upgrade(), weak.upgrade()) {
                    Pill(pill).undo(&message);
                }
            });
            row.append(&undo);
            row.append(&key);
        }
        message
    }

    fn undo(&self, message: &Rc<Message>) {
        let undo = message.on_undo.borrow_mut().take();
        self.sink(message);
        if let Some(undo) = undo {
            undo();
        }
    }

    /// Say what a locked note is waiting for, until told `None`.
    pub fn set_busy(&self, text: Option<&str>) {
        let inner = &self.0;
        match text {
            Some(text) => {
                inner.busy_label.set_text(text);
                inner.loader.start();
                sunup(&inner.busy);
            }
            None => {
                inner.loader.stop();
                sunset(&inner.busy);
            }
        }
    }

    /// Ctrl+Z: the newest action first, then the one before it.
    /// `false` when there is nothing here to undo, or the key belongs to a
    /// text: a field being typed in, or a note edited since.
    pub fn undo_by_key(&self) -> bool {
        let in_field = self
            .0
            .root
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is::<gtk4::Text>());
        let Some(message) = self.newest_undo() else {
            return false;
        };
        if in_field || message.typed_since.get() {
            return false;
        }
        self.undo(&message);
        true
    }

    /// The note under the pills was edited.
    pub fn text_edited(&self) {
        for message in self.0.shown.borrow().iter() {
            message.typed_since.set(true);
        }
    }

    fn newest_undo(&self) -> Option<Rc<Message>> {
        let shown = self.0.shown.borrow();
        shown.iter().rfind(|m| m.kind == Kind::Undo).cloned()
    }

    /// The key's name is on the one pill it is for.
    fn mark_key(&self) {
        let newest = self.newest_undo();
        for message in self.0.shown.borrow().iter() {
            let its = newest.as_ref().is_some_and(|m| Rc::ptr_eq(m, message));
            message.key.set_visible(its);
        }
    }

    /// Room for a message nobody here asked for.
    fn has_room(&self) -> bool {
        let shown = self.0.shown.borrow();
        shown.len() < MAX_PILLS || shown.iter().any(|m| m.kind == Kind::Plain)
    }

    /// On screen, in the window with the focus.
    fn is_in_front(&self) -> bool {
        let root = &self.0.root;
        root.is_mapped()
            && root
                .root()
                .and_downcast::<gtk4::Window>()
                .is_some_and(|window| window.is_active())
    }

    /// Give `message` its full time from now.
    fn start(&self, message: &Rc<Message>) {
        message.cancel_timer();
        message.clock.reset();
        message.line.queue_draw();
        if !(self.0.root.is_mapped() && self.0.hover.contains_pointer()) {
            self.run(message);
        }
    }

    fn run(&self, message: &Rc<Message>) {
        message.cancel_timer();
        message.clock.run();
        let left = UNDO_WINDOW.saturating_sub(message.clock.elapsed());
        let pill = Rc::downgrade(&self.0);
        let weak = Rc::downgrade(message);
        let id = glib::timeout_add_local_once(left, move || {
            let Some(message) = weak.upgrade() else {
                return;
            };
            message.timer.borrow_mut().take();
            if let Some(pill) = pill.upgrade() {
                Pill(pill).sink(&message);
            }
        });
        *message.timer.borrow_mut() = Some(id);
        // Draws the line on while its clock runs.
        if message.clock.drawing.replace(true) {
            return;
        }
        let clock = Rc::downgrade(&message.clock);
        message.line.add_tick_callback(move |line, _| {
            line.queue_draw();
            let Some(clock) = clock.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let on = clock.since.get().is_some() && clock.part() < 1.0;
            clock.drawing.set(on);
            if on {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    fn hold(&self) {
        for message in self.0.shown.borrow().iter() {
            message.cancel_timer();
            message.clock.pause();
        }
    }

    fn resume(&self) {
        for message in self.0.shown.borrow().iter() {
            if message.clock.since.get().is_none() {
                self.run(message);
            }
        }
    }

    /// Down behind the strip, or behind the pill below it. Its Undo is over.
    fn sink(&self, message: &Rc<Message>) {
        message.cancel_timer();
        message.clock.pause();
        message.on_undo.borrow_mut().take();
        self.0
            .shown
            .borrow_mut()
            .retain(|m| !Rc::ptr_eq(m, message));
        self.mark_key();
        sunset(&message.revealer);
        let root = self.0.root.downgrade();
        let revealer = message.revealer.downgrade();
        let gone = Duration::from_millis(u64::from(SUNSET_MS) + 100);
        glib::timeout_add_local_once(gone, move || {
            if let (Some(root), Some(revealer)) = (root.upgrade(), revealer.upgrade()) {
                root.remove(&revealer);
            }
        });
    }

    #[cfg(test)]
    pub fn busy_text(&self) -> Option<String> {
        let shown = self.0.busy.reveals_child();
        shown.then(|| self.0.busy_label.text().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gtk_test::with_gtk;

    fn texts(pill: &Pill) -> Vec<String> {
        let shown = pill.0.shown.borrow();
        shown.iter().map(|m| m.text.clone()).collect()
    }

    /// Shows an Undo that writes its name down.
    fn offer(pill: &Pill, name: &'static str, log: &Rc<RefCell<Vec<&'static str>>>) {
        let log = log.clone();
        pill.show(name, move || log.borrow_mut().push(name));
    }

    #[test]
    fn ctrl_z_undoes_the_newest_first_and_each_once() {
        with_gtk(|| {
            let pill = Pill::new();
            let log = Rc::default();
            assert!(!pill.undo_by_key(), "nothing shown yet");
            offer(&pill, "a", &log);
            offer(&pill, "b", &log);
            pill.notice("Pinned");
            assert!(pill.undo_by_key());
            assert_eq!(texts(&pill), ["a", "Pinned"], "it sets at once");
            assert!(pill.undo_by_key());
            assert!(!pill.undo_by_key(), "a third press is not for the pills");
            assert_eq!(*log.borrow(), ["b", "a"]);
        });
    }

    #[test]
    fn typing_takes_ctrl_z_from_the_pills_that_were_up() {
        with_gtk(|| {
            let pill = Pill::new();
            let log = Rc::default();
            offer(&pill, "a", &log);
            pill.text_edited();
            assert!(!pill.undo_by_key());
            offer(&pill, "b", &log);
            assert!(pill.undo_by_key(), "a newer action has it again");
            assert!(!pill.undo_by_key());
            assert_eq!(*log.borrow(), ["b"]);
        });
    }

    #[test]
    fn only_the_pill_ctrl_z_is_for_names_the_key() {
        with_gtk(|| {
            let pill = Pill::new();
            let named = |pill: &Pill| {
                let shown = pill.0.shown.borrow();
                shown
                    .iter()
                    .map(|m| m.key.get_visible())
                    .collect::<Vec<_>>()
            };
            pill.show("a", || {});
            pill.show("b", || {});
            pill.error("c");
            assert_eq!(named(&pill), [false, true, false]);
            pill.undo_by_key();
            assert_eq!(named(&pill), [true, false]);
        });
    }

    #[test]
    fn a_plain_message_makes_room_then_an_undo_then_an_error() {
        use Kind::{Error, Plain, Undo};
        assert_eq!(goes_first(&[Undo, Plain]), None);
        assert_eq!(goes_first(&[Error, Undo, Plain]), Some(2));
        assert_eq!(goes_first(&[Error, Undo, Undo]), Some(1));
        assert_eq!(goes_first(&[Error, Error, Error]), Some(0));
    }

    #[test]
    fn a_burst_never_shows_more_than_three() {
        with_gtk(|| {
            let pill = Pill::new();
            pill.show("a", || {});
            for text in ["b", "c", "d", "e"] {
                pill.notice(text);
            }
            assert_eq!(texts(&pill), ["a", "d", "e"]);
        });
    }

    #[test]
    fn the_same_message_again_is_one_pill_but_every_undo_has_its_own() {
        with_gtk(|| {
            let pill = Pill::new();
            pill.notice("Pinned");
            pill.notice("Pinned");
            assert_eq!(texts(&pill), ["Pinned"]);
            pill.error("Pinned");
            pill.show("Moved", || {});
            pill.show("Moved", || {});
            assert_eq!(texts(&pill), ["Pinned", "Moved", "Moved"]);
        });
    }

    #[test]
    fn a_message_from_elsewhere_never_pushes_out_an_undo_or_an_error() {
        with_gtk(|| {
            let pill = Pill::new();
            pill.show("a", || {});
            pill.error("b");
            assert!(pill.has_room());
            pill.show("c", || {});
            assert!(!pill.has_room());
            pill.undo_by_key();
            pill.notice("d");
            assert!(pill.has_room());
        });
    }

    #[test]
    fn holding_stops_every_clock_and_letting_go_starts_them() {
        with_gtk(|| {
            let pill = Pill::new();
            pill.show("a", || {});
            pill.notice("b");
            let running = |pill: &Pill| {
                let shown = pill.0.shown.borrow();
                shown
                    .iter()
                    .map(|m| (m.clock.since.get().is_some(), m.timer.borrow().is_some()))
                    .collect::<Vec<_>>()
            };
            pill.hold();
            assert_eq!(running(&pill), [(false, false); 2]);
            pill.resume();
            assert_eq!(running(&pill), [(true, true); 2]);
        });
    }

    #[test]
    fn the_line_runs_clockwise_from_the_top_left_and_back() {
        // 101 by 51: 100 + 50 + 100 + 50 to go.
        let drawn = |part| countdown_edges(101.0, 51.0, part).map(|(_, _, w, h)| w.max(h));
        let at = |part| countdown_edges(101.0, 51.0, part);
        assert_eq!(at(0.0).map(|(_, _, w, h)| w * h), [0.0; 4]);
        assert_eq!(at(1.0 / 6.0)[0], (0.0, 0.0, 50.0, 1.0));
        assert_eq!(at(0.5)[1], (100.0, 0.0, 1.0, 50.0));
        assert_eq!(at(0.5)[2].2, 0.0, "the bottom comes after the right");
        assert_eq!(at(2.0 / 3.0)[2], (51.0, 50.0, 50.0, 1.0));
        assert_eq!(drawn(1.0), [100.0, 50.0, 100.0, 50.0]);
        assert_eq!(drawn(7.0), drawn(1.0), "a late frame draws no further");
    }

    #[test]
    fn a_running_job_keeps_its_pill_under_the_messages() {
        with_gtk(|| {
            let pill = Pill::new();
            assert_eq!(pill.busy_text(), None);
            pill.set_busy(Some("Transcribing"));
            for text in ["a", "b", "c", "d"] {
                pill.notice(text);
            }
            assert_eq!(pill.busy_text().as_deref(), Some("Transcribing"));
            let last = pill.0.root.last_child();
            assert_eq!(last.as_ref(), Some(pill.0.busy.upcast_ref()));
            pill.set_busy(None);
            assert_eq!(pill.busy_text(), None);
        });
    }

    #[test]
    fn a_long_message_shortens_and_leaves_undo_its_room() {
        with_gtk(|| {
            let width = |text: &str| {
                let pill = Pill::new();
                pill.show(text, || {});
                pill.0.root.measure(Orientation::Horizontal, -1).0
            };
            let (short, long) = (width("Moved"), width(&"long ".repeat(200)));
            assert!(long <= short + 40, "{long} against {short}");
        });
    }

    #[test]
    fn with_no_window_in_front_nothing_is_said_here() {
        with_gtk(|| {
            let pill = Pill::new();
            assert!(!say("Transcript ready", false));
            assert!(texts(&pill).is_empty());
        });
    }

    #[test]
    fn a_pill_that_is_up_does_not_outlive_its_window() {
        with_gtk(|| {
            let pill = Pill::new();
            pill.show("Moved", || {});
            let gone = Rc::downgrade(&pill.0);
            let message = Rc::downgrade(&pill.0.shown.borrow()[0]);
            drop(pill);
            assert!(gone.upgrade().is_none());
            assert!(message.upgrade().is_none());
        });
    }
}
