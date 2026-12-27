//! Library-side Inbox adoption. The scan (moves, ffmpeg) runs on a worker
//! thread; results come back on the main loop, where we announce, queue
//! audio transcriptions one at a time, and refresh the list.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4::glib;
use gtk4::prelude::*;
use notataka_core::{Adopted, InboxScan, RecordingTarget};

use crate::ctx::Ctx;

/// Settle retries per run (about a minute); a file that never settles is
/// left for the next focus-in rather than polled for the life of the window.
const MAX_RETRIES: u32 = 30;

pub struct InboxWatch {
    ctx: Rc<RefCell<Ctx>>,
    sizes: RefCell<HashMap<PathBuf, u64>>,
    busy: Cell<bool>,
    retry_armed: Cell<bool>,
    retries: Cell<u32>,
    queue: RefCell<VecDeque<Adopted>>,
    pumping: Cell<bool>,
    hint: gtk4::Label,
    on_adopted: Box<dyn Fn()>,
}

impl InboxWatch {
    pub fn new(
        ctx: Rc<RefCell<Ctx>>,
        hint: gtk4::Label,
        on_adopted: impl Fn() + 'static,
    ) -> Rc<Self> {
        hint.set_label(notataka_core::FFMPEG_MISSING);
        hint.set_visible(false);
        Rc::new(Self {
            ctx,
            sizes: RefCell::default(),
            busy: Cell::new(false),
            retry_armed: Cell::new(false),
            retries: Cell::new(0),
            queue: RefCell::default(),
            pumping: Cell::new(false),
            hint,
            on_adopted: Box::new(on_adopted),
        })
    }

    /// A fresh run from map or focus-in: the settle-retry budget starts over.
    pub fn scan(self: &Rc<Self>) {
        self.retries.set(0);
        self.rescan();
    }

    fn rescan(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        let (root, folder) = {
            let ctx = self.ctx.borrow();
            (ctx.vault.root().to_path_buf(), ctx.inbox.dir.clone())
        };
        let previous = self.sizes.borrow().clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let scan = notataka_core::Vault::open(&root).and_then(|vault| {
                notataka_core::adopt_inbox(
                    &vault,
                    &folder,
                    notataka_core::Ffmpeg::system().as_ref(),
                    &previous,
                )
            });
            let _ = tx.send(scan);
        });
        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(100), move || match rx.try_recv() {
            Ok(result) => {
                this.busy.set(false);
                this.finish(result);
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                this.busy.set(false);
                glib::ControlFlow::Break
            }
        });
    }

    fn finish(self: &Rc<Self>, result: std::io::Result<InboxScan>) {
        let scan = match result {
            Ok(scan) => scan,
            Err(err) => {
                eprintln!("notataka: inbox scan failed: {err}");
                return;
            }
        };
        self.sizes.replace(scan.sizes.clone());
        self.hint.set_visible(scan.ffmpeg_missing);
        crate::cli::announce_scan(&scan);
        if !scan.adopted.is_empty() {
            self.queue
                .borrow_mut()
                .extend(scan.adopted.iter().filter(|a| a.wav.is_some()).cloned());
            (self.on_adopted)();
            self.pump();
        }
        // Something is still syncing: look again once it has had time to
        // settle, but not forever; the next focus-in starts a fresh run.
        if scan.pending && self.retries.get() < MAX_RETRIES && !self.retry_armed.replace(true) {
            self.retries.set(self.retries.get() + 1);
            let this = self.clone();
            glib::timeout_add_local_once(
                notataka_core::inbox::SETTLE + Duration::from_millis(200),
                move || {
                    this.retry_armed.set(false);
                    this.rescan();
                },
            );
        }
    }

    /// Start queued transcriptions one at a time, after any ramble in flight.
    fn pump(self: &Rc<Self>) {
        if self.pumping.replace(true) {
            return;
        }
        let this = self.clone();
        // Keep Notataka running until the queue is empty: each job holds
        // the application only while it runs, so closing the window between
        // two of them used to drop the rest. Released when this timer ends.
        let hold = crate::jobs::JobHold::new();
        glib::timeout_add_local(Duration::from_millis(500), move || {
            let _queue_hold = &hold;
            if crate::ramble_window::any_transcribing() {
                return glib::ControlFlow::Continue;
            }
            let Some(next) = this.queue.borrow_mut().pop_front() else {
                this.pumping.set(false);
                return glib::ControlFlow::Break;
            };
            let (Some(wav), Some(stem)) = (
                next.wav.clone(),
                notataka_core::note_stem(&next.note).map(str::to_string),
            ) else {
                return glib::ControlFlow::Continue;
            };
            let (root, ai) = {
                let ctx = this.ctx.borrow();
                (ctx.vault.root().to_path_buf(), ctx.ai.clone())
            };
            crate::ramble_window::start_background_transcribe(
                root,
                RecordingTarget {
                    wav_path: wav,
                    stem,
                    note_path: next.note,
                },
                next.header,
                ai,
            );
            glib::ControlFlow::Continue
        });
    }
}
