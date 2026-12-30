//! The edit queue: one thread runs every edit the UI asks for, in the order
//! it was asked, so the window's own thread never waits for the model.
//!
//! Gesture steps that were overtaken while they waited are answered without
//! being run: only the newest one matters.

use crate::{App, AppError, Result};
use cl_core::Time;
use cl_model::{ApplyResult, Command, LiveReply};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Weak};

type Job = Box<dyn FnOnce(&App) + Send>;

/// A gesture step as one comparable number: later gestures and later steps win.
fn stamp(id: u32, seq: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(seq)
}

#[derive(Debug)]
pub struct EditQueue {
    tx: Sender<Job>,
    /// The newest gesture step that was asked for.
    newest: Arc<AtomicU64>,
}

impl EditQueue {
    pub fn new(app: &Arc<App>) -> Self {
        let (tx, rx) = channel::<Job>();
        let app: Weak<App> = Arc::downgrade(app);
        let spawned = std::thread::Builder::new().name("edits".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                let Some(app) = app.upgrade() else { return };
                job(&app);
            }
        });
        if let Err(e) = spawned {
            tracing::error!(%e, "cannot start the edit thread");
        }
        Self { tx, newest: Arc::new(AtomicU64::new(0)) }
    }

    /// Queues `f`; `done` gets its result on the edit thread.
    pub fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&App) -> Result<T> + Send + 'static,
        done: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        // A closed queue drops `done`; the caller sees its channel close.
        let _ = self.tx.send(Box::new(move |app| done(f(app))));
    }

    /// Queues a gesture step (see [`App::live_update`]).
    #[allow(clippy::too_many_arguments)]
    pub fn live_update(
        &self,
        id: u32,
        seq: u32,
        commands: Vec<Command>,
        want_layout: bool,
        preview: Option<Time>,
        done: impl FnOnce(Result<LiveReply>) + Send + 'static,
    ) {
        let me = stamp(id, seq);
        self.newest.fetch_max(me, Ordering::AcqRel);
        let newest = self.newest.clone();
        self.run(
            move |app| {
                if newest.load(Ordering::Acquire) > me {
                    return Ok(LiveReply { seq, superseded: true, ..LiveReply::default() });
                }
                app.live_update(id, seq, commands, want_layout, preview)
            },
            done,
        );
    }

    /// Queues the end of a gesture; its waiting steps are skipped.
    pub fn live_commit(
        &self,
        id: u32,
        label: String,
        commands: Vec<Command>,
        done: impl FnOnce(Result<ApplyResult>) + Send + 'static,
    ) {
        self.newest.fetch_max(stamp(id, u32::MAX), Ordering::AcqRel);
        self.run(move |app| app.live_commit(id, &label, commands), done);
    }

    pub fn live_cancel(&self, id: u32, done: impl FnOnce(Result<()>) + Send + 'static) {
        self.newest.fetch_max(stamp(id, u32::MAX), Ordering::AcqRel);
        self.run(move |app| app.live_cancel(id), done);
    }

    /// Like [`Self::run`], waiting for the result (tests, shutdown).
    pub fn wait<T: Send + 'static>(&self, f: impl FnOnce(&App) -> Result<T> + Send + 'static) -> Result<T> {
        let (tx, rx) = channel();
        self.run(f, move |r| {
            let _ = tx.send(r);
        });
        rx.recv().map_err(|_| AppError::Internal("the edit queue stopped".into()))?
    }
}
