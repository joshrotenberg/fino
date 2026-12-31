//! Events that tasks wait for, and the queue that collects the fired ones.
use std::sync::{Arc, Mutex};

use mlua::UserData;

use crate::event_loop::{EventLoop, Shared};

/// The fired event slots of one task scope.
pub(crate) struct WakeQueue {
    fired: Mutex<Vec<u64>>,
    // Absent when the thread had no loop to wake. Its scope then looks at
    // the queue on a timer.
    shared: Option<Arc<Shared>>,
}

impl WakeQueue {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            fired: Mutex::default(),
            shared: EventLoop::current()
                .ok()
                .map(|event_loop| event_loop.shared()),
        })
    }

    fn push(&self, slot: u64) {
        self.fired.lock().unwrap().push(slot);
        if let Some(shared) = &self.shared {
            shared.wake();
        }
    }

    /// Whether a fired slot interrupts the loop's sleep.
    pub(crate) fn wakes_loop(&self) -> bool {
        self.shared.is_some()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.fired.lock().unwrap().is_empty()
    }

    #[cfg(all(test, feature = "host"))]
    pub(crate) fn fired(&self) -> Vec<u64> {
        self.fired.lock().unwrap().clone()
    }

    /// Move the fired slots into `out`, an array the scheduler reuses.
    pub(crate) fn drain(&self, out: &mlua::Table) -> mlua::Result<usize> {
        let mut fired = self.fired.lock().unwrap();
        for (index, slot) in fired.iter().enumerate() {
            out.raw_set(index + 1, *slot as f64)?;
        }
        let count = fired.len();
        fired.clear();
        Ok(count)
    }
}

#[derive(Default)]
struct SignalState {
    notified: bool,
    waiters: Vec<(Arc<WakeQueue>, u64)>,
}

/// A condition a task can wait for, such as a readable socket. A provider
/// exposes it to Luau as userdata and the task yields it to its scheduler.
/// Notifying is safe from any thread.
#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<Mutex<SignalState>>);

impl UserData for Signal {}

impl Signal {
    /// Wake the longest waiting task, or remember the event for the next one.
    pub(crate) fn notify(&self) {
        let waiter = {
            let mut state = self.0.lock().unwrap();
            if state.waiters.is_empty() {
                state.notified = true;
                return;
            }
            state.waiters.remove(0)
        };
        waiter.0.push(waiter.1);
    }

    /// Wake every waiting task, for a change such as a closed resource.
    #[cfg(feature = "host")]
    pub(crate) fn notify_all(&self) {
        let waiters = {
            let mut state = self.0.lock().unwrap();
            state.notified = true;
            std::mem::take(&mut state.waiters)
        };
        for (queue, slot) in waiters {
            queue.push(slot);
        }
    }

    /// Forget an earlier event. Call this before checking the resource, so an
    /// event that arrives during the check is kept.
    #[cfg(feature = "host")]
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap().notified = false;
    }

    /// Register a waiter. Returns true when the event already fired, in
    /// which case the waiter is not registered.
    pub(crate) fn arm(&self, queue: &Arc<WakeQueue>, slot: u64) -> bool {
        let mut state = self.0.lock().unwrap();
        if state.notified {
            state.notified = false;
            return true;
        }
        state.waiters.push((queue.clone(), slot));
        false
    }

    /// Withdraw a waiter. Returns false when the signal had already chosen
    /// it, so the caller can offer that wake-up to another waiter.
    pub(crate) fn disarm(&self, queue: &Arc<WakeQueue>, slot: u64) -> bool {
        let mut state = self.0.lock().unwrap();
        let waiting = state.waiters.len();
        state
            .waiters
            .retain(|(waiting, armed)| !(Arc::ptr_eq(waiting, queue) && *armed == slot));
        state.waiters.len() < waiting
    }
}
