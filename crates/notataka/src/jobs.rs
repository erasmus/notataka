use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gio, glib};

use crate::busy::{Busy, BusyGuard};

/// Keeps the GtkApplication alive while a transcribe or cleanup job runs.
/// Without this the process exits when the last window closes and kills voxtype.
/// Wraps gio's hold guard, which releases on drop. A hold made for a note
/// also locks that note in the editor until it is dropped.
pub struct JobHold(
    #[allow(dead_code)] Option<gio::ApplicationHoldGuard>,
    #[allow(dead_code)] Option<BusyGuard>,
);

impl JobHold {
    pub fn new() -> Self {
        Self(gio::Application::default().map(|app| app.hold()), None)
    }

    pub fn for_note(path: &std::path::Path, kind: Busy) -> Self {
        Self(
            gio::Application::default().map(|app| app.hold()),
            Some(BusyGuard::new(path, kind)),
        )
    }
}

/// How often a running job is asked for its result.
pub const JOB_POLL: Duration = Duration::from_millis(250);

/// A running job. Taking it out ends the polling.
pub type Slot<J> = Rc<RefCell<Option<J>>>;

/// Ask the job in `slot` for its result until it has one, then hand the job
/// and the result to `done`. Emptied from outside (cancelled): `done` is
/// never called.
pub fn poll<J: 'static, R: 'static>(
    slot: Slot<J>,
    mut reap: impl FnMut(&mut J) -> Option<R> + 'static,
    done: impl FnOnce(J, R) + 'static,
) {
    let mut done = Some(done);
    glib::timeout_add_local(JOB_POLL, move || {
        let result = match slot.borrow_mut().as_mut() {
            Some(job) => reap(job),
            None => return glib::ControlFlow::Break,
        };
        let Some(result) = result else {
            return glib::ControlFlow::Continue;
        };
        let job = slot.borrow_mut().take();
        if let (Some(job), Some(done)) = (job, done.take()) {
            done(job, result);
        }
        glib::ControlFlow::Break
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::gtk_test::{wait_until, with_gtk};

    #[test]
    fn a_job_is_polled_until_it_answers_and_then_handed_over_once() {
        with_gtk(|| {
            let slot = Rc::new(RefCell::new(Some(0)));
            let got = Rc::new(Cell::new(None));
            let reap = |asked: &mut i32| {
                *asked += 1;
                (*asked == 2).then_some("done")
            };
            let out = got.clone();
            poll(slot.clone(), reap, move |asked, r| {
                out.set(Some((asked, r)))
            });
            assert!(wait_until(|| got.get().is_some()));
            assert_eq!(got.get(), Some((2, "done")));
            assert!(slot.borrow().is_none());
        });
    }

    #[test]
    fn a_job_taken_out_never_reports() {
        with_gtk(|| {
            let slot = Rc::new(RefCell::new(Some(())));
            let done = Rc::new(Cell::new(false));
            let out = done.clone();
            poll(slot.clone(), |_| Some(()), move |_, _| out.set(true));
            slot.borrow_mut().take();
            // The poll holds the slot until its next look.
            assert!(wait_until(|| Rc::strong_count(&slot) == 1));
            assert!(!done.get());
        });
    }
}
