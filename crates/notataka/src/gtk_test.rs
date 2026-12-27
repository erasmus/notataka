//! Runs a test body on the one thread GTK allows. Test threads are many, and
//! `gtk4::init` panics on the second one that calls it.

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;
type Outcome = Result<(), Box<dyn Any + Send>>;

/// `None` when there is no display.
fn gtk_thread() -> Option<&'static Mutex<mpsc::Sender<Job>>> {
    static THREAD: OnceLock<Option<Mutex<mpsc::Sender<Job>>>> = OnceLock::new();
    THREAD
        .get_or_init(|| {
            let (jobs, inbox) = mpsc::channel::<Job>();
            let (ready, is_ready) = mpsc::channel();
            std::thread::spawn(move || {
                let ok = gtk4::init().is_ok();
                let _ = ready.send(ok);
                if ok {
                    inbox.iter().for_each(|job| job());
                }
            });
            is_ready.recv().unwrap_or(false).then(|| Mutex::new(jobs))
        })
        .as_ref()
}

/// Run `body` with GTK initialised. Skipped without a display, except in CI,
/// where a missing display is a broken job and not a pass. Bodies must
/// not show a window: the display may be somebody's desktop.
pub fn with_gtk(body: impl FnOnce() + Send + 'static) {
    let Some(thread) = gtk_thread() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no display in CI: run the tests under xvfb-run"
        );
        eprintln!("no display: skipped");
        return;
    };
    let (done, outcome) = mpsc::channel::<Outcome>();
    thread
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send(Box::new(move || {
            let _ = done.send(catch_unwind(AssertUnwindSafe(body)));
        }))
        .expect("the GTK thread runs until the process ends");
    if let Err(panic) = outcome.recv().expect("the GTK thread answers") {
        resume_unwind(panic);
    }
}

/// Let idle work and just-dropped sources settle.
pub fn settle() {
    let main = gtk4::glib::MainContext::default();
    while main.pending() {
        main.iteration(false);
    }
}

/// Run the main loop until `done`, for at most five seconds.
pub fn wait_until(done: impl Fn() -> bool) -> bool {
    let main = gtk4::glib::MainContext::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done() {
        if std::time::Instant::now() > deadline {
            return false;
        }
        if !main.iteration(false) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    true
}

thread_local! {
    static APP: std::cell::OnceCell<gtk4::Application> = const { std::cell::OnceCell::new() };
}

/// An application that has started, for building windows. One for all tests:
/// a second one cannot register while the first is on the session bus.
pub fn app() -> gtk4::Application {
    use gtk4::prelude::*;
    APP.with(|app| {
        app.get_or_init(|| {
            let app = gtk4::Application::new(None::<&str>, gtk4::gio::ApplicationFlags::NON_UNIQUE);
            app.register(gtk4::gio::Cancellable::NONE)
                .expect("the test application starts");
            app
        })
        .clone()
    })
}
