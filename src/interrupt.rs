//! Cooperative interruption, independent of signals or terminal ownership.
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
struct State {
    next: AtomicU64,
    active: AtomicU64,
    cancelled: AtomicU64,
    delivered: AtomicU64,
}

/// A thread-safe handle to request interruption of the current runtime operation.
/// Requests made while idle are ignored. It never interrupts a different future operation.
#[derive(Clone, Default)]
pub struct InterruptHandle(Arc<State>);

#[derive(Debug)]
pub struct Interrupted;

impl fmt::Display for Interrupted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("evaluation interrupted")
    }
}
impl std::error::Error for Interrupted {}

impl InterruptHandle {
    /// Returns whether an active operation was observed, not proof it has stopped.
    /// This method uses only atomics and is safe to call from a signal handler.
    pub fn request(&self) -> bool {
        let id = self.0.active.load(Ordering::Acquire);
        if id == 0 {
            return false;
        }
        self.0.cancelled.fetch_max(id, Ordering::AcqRel);
        true
    }

    pub fn is_requested(&self) -> bool {
        let id = self.0.active.load(Ordering::Acquire);
        id != 0 && self.0.cancelled.load(Ordering::Acquire) >= id
    }

    /// Call periodically inside a cooperative Rust callback and propagate errors.
    pub fn check(&self) -> mlua::Result<()> {
        let id = self.0.active.load(Ordering::Acquire);
        if id != 0 && self.0.cancelled.load(Ordering::Acquire) >= id {
            self.0.delivered.fetch_max(id, Ordering::AcqRel);
            Err(mlua::Error::external(Interrupted))
        } else {
            Ok(())
        }
    }

    pub(crate) fn hook(&self) -> mlua::Result<mlua::VmState> {
        let id = self.0.active.load(Ordering::Acquire);
        if id != 0 && self.0.delivered.load(Ordering::Acquire) < id {
            self.check()?;
        }
        // Deliver once so Lua can unwind through its error handler without the
        // hook raising a second error inside that handler. This is cooperative,
        // not a resource sandbox: Lua code can catch an interruption error.
        Ok(mlua::VmState::Continue)
    }

    pub(crate) fn enter(&self) -> Operation {
        let owns = self.0.active.load(Ordering::Acquire) == 0;
        if owns {
            let id = self.0.next.fetch_add(1, Ordering::AcqRel) + 1;
            self.0.active.store(id, Ordering::Release);
        }
        Operation {
            handle: self.clone(),
            owns,
        }
    }
}

pub(crate) struct Operation {
    handle: InterruptHandle,
    owns: bool,
}
impl Drop for Operation {
    fn drop(&mut self) {
        if self.owns {
            self.handle.0.active.store(0, Ordering::Release);
        }
    }
}
