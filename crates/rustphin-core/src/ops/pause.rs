//! Pause and resume of a running operation (W-286). Every thread that copies
//! waits at the gate between files and between the steps of a large one, so
//! a pause takes effect within one [`crate::COPY_STEP`] and leaves nothing
//! half done that a stop would not clean up.

use std::sync::{
    Arc, Condvar, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// A gate that an operation's threads pass, and wait at while it is closed.
/// Clones are one gate. A stopped operation passes always.
#[derive(Debug, Clone, Default)]
pub struct Gate(Arc<State>);

#[derive(Debug, Default)]
struct State {
    paused: AtomicBool,
    stopped: AtomicBool,
    lock: Mutex<()>,
    changed: Condvar,
}

impl Gate {
    /// Closes the gate (`paused`) or opens it.
    pub fn pause(&self, paused: bool) {
        self.set(&self.0.paused, paused);
    }

    /// Stops the operation: whoever waits goes on, to end.
    pub fn stop(&self) {
        self.set(&self.0.stopped, true);
    }

    /// Whether the operation was stopped.
    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }

    fn set(&self, flag: &AtomicBool, to: bool) {
        // Under the lock, so that no waiter misses it between its look at
        // the flags and its sleep.
        let _held = self.0.lock.lock().unwrap_or_else(PoisonError::into_inner);
        flag.store(to, Ordering::Relaxed);
        self.0.changed.notify_all();
    }

    fn is_closed(&self) -> bool {
        self.0.paused.load(Ordering::Relaxed) && !self.is_stopped()
    }

    /// Waits while the gate is closed.
    pub fn pass(&self) {
        if !self.is_closed() {
            return;
        }
        let mut held = self.0.lock.lock().unwrap_or_else(PoisonError::into_inner);
        while self.is_closed() {
            held = self
                .0
                .changed
                .wait(held)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Whether `request` can be paused: those that copy content or move entries
/// one by one.
pub fn can_pause(request: &super::Request) -> bool {
    use super::Request as R;
    matches!(
        request,
        R::Copy { .. } | R::Duplicate { .. } | R::Move { .. }
    )
}
