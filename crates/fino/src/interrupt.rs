//! Cooperative interruption, independent of signals or terminal ownership.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::{cell::RefCell, fmt};

const REQUESTED: u64 = 1;
const PENDING: u64 = 2;
const GENERATION_STEP: u64 = 4;

#[derive(Default)]
struct State {
    owner: Mutex<Owner>,
    // Zero when idle. The upper bits identify the operation, the lower bits
    // record sticky cancellation and a request still to be delivered.
    active: AtomicU64,
}

#[derive(Default)]
struct Owner {
    thread: Option<ThreadId>,
    generation: u64,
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

// The compiler creates isolated transformer VMs synchronously on the
// operation thread. Only Fino-owned VMs inherit this hook.
thread_local! {
    static ACTIVE: RefCell<Option<InterruptHandle>> = const { RefCell::new(None) };
}

impl InterruptHandle {
    pub(crate) fn active() -> Option<Self> {
        ACTIVE.with_borrow(Clone::clone)
    }

    pub(crate) fn check_active() -> mlua::Result<()> {
        if let Some(handle) = Self::active() {
            handle.check()?;
        }
        Ok(())
    }

    /// Returns whether an active operation was observed, not proof it has stopped.
    /// This method uses only atomics and is safe to call from a signal handler.
    pub fn request(&self) -> bool {
        let start = self.0.active.load(Ordering::Acquire);
        if start == 0 {
            return false;
        }
        // If the observed operation finished, a delayed request must never
        // interrupt the next one. The handler does not acquire the owner lock.
        let mut state = start;
        while state / GENERATION_STEP == start / GENERATION_STEP {
            match self.0.active.compare_exchange_weak(
                state,
                state | REQUESTED | PENDING,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(current) => state = current,
            }
        }
        false
    }

    pub fn is_requested(&self) -> bool {
        self.0.active.load(Ordering::Acquire) & REQUESTED != 0
    }

    /// Call periodically inside a cooperative Rust callback and propagate errors.
    pub fn check(&self) -> mlua::Result<()> {
        let state = self.0.active.load(Ordering::Acquire);
        if state & REQUESTED != 0 {
            self.take_pending(state);
            Err(mlua::Error::external(Interrupted))
        } else {
            Ok(())
        }
    }

    /// Connect this handle to an owned VM. An embedding application can keep
    /// its existing interrupt hook and use the handle for process calls only.
    pub fn install_vm_hook(&self, lua: &mlua::Lua) {
        let handle = self.clone();
        lua.set_interrupt(move |_| handle.hook());
    }

    fn hook(&self) -> mlua::Result<mlua::VmState> {
        if self.take_pending(self.0.active.load(Ordering::Acquire)) {
            return Err(mlua::Error::external(Interrupted));
        }
        Ok(mlua::VmState::Continue)
    }

    // Let Luau unwind without raising the same error twice. If the script
    // catches that error, a later request will set PENDING again.
    fn take_pending(&self, state: u64) -> bool {
        state & PENDING != 0
            && self.0.owner.lock().unwrap().thread == Some(thread::current().id())
            && self
                .0
                .active
                .compare_exchange(state, state & !PENDING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }

    /// Run a cancellable operation. Nested calls on the owning thread share
    /// it. Using the same handle concurrently from a different operation
    /// thread returns an error before the closure runs.
    pub fn run<T>(&self, f: impl FnOnce() -> mlua::Result<T>) -> mlua::Result<T> {
        let operation = self.enter()?;
        let result = f()?;
        operation.finish()?;
        Ok(result)
    }

    fn enter(&self) -> mlua::Result<Operation> {
        let thread = thread::current().id();
        let mut owner = self.0.owner.lock().unwrap();
        let owns = owner.thread.is_none();
        if owns {
            owner.generation = owner
                .generation
                .checked_add(GENERATION_STEP)
                .ok_or_else(|| mlua::Error::runtime("interrupt generation exhausted"))?;
            owner.thread = Some(thread);
            self.0.active.store(owner.generation, Ordering::Release);
        } else if owner.thread != Some(thread) {
            return Err(mlua::Error::runtime(
                "interrupt handle already active on another thread",
            ));
        }
        Ok(Operation {
            handle: self.clone(),
            previous: ACTIVE.replace(Some(self.clone())),
            owns,
        })
    }
}

struct Operation {
    handle: InterruptHandle,
    previous: Option<InterruptHandle>,
    owns: bool,
}

impl Operation {
    fn finish(&self) -> mlua::Result<()> {
        if !self.owns {
            return self.handle.check();
        }
        // Settle the last request and close the signal handler's active
        // operation in one step. Drop releases ownership afterward.
        let state = self.handle.0.active.swap(0, Ordering::AcqRel);
        if state & REQUESTED != 0 {
            return Err(mlua::Error::external(Interrupted));
        }
        Ok(())
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        ACTIVE.set(self.previous.take());
        if self.owns {
            let mut owner = self.handle.0.owner.lock().unwrap();
            self.handle.0.active.store(0, Ordering::Release);
            owner.thread = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_settles_interrupts_before_releasing_ownership() {
        let handle = InterruptHandle::default();
        let operation = handle.enter().unwrap();
        handle.check().unwrap();
        assert!(handle.request());
        let error = operation.finish().unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        assert!(!handle.request());
        drop(operation);

        let operation = handle.enter().unwrap();
        operation.finish().unwrap();
        // The guard is still alive, but a new signal cannot attach to it.
        assert!(!handle.request());
        drop(operation);
        assert_eq!(handle.run(|| Ok(42)).unwrap(), 42);
    }

    #[test]
    fn nested_operations_share_the_owner_and_concurrent_operations_are_rejected() {
        let handle = InterruptHandle::default();
        let result = handle.run(|| {
            handle.run(|| Ok(()))?;
            thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let other = handle.clone();
                        let err = other
                            .run::<()>(|| panic!("unowned operation started"))
                            .unwrap_err();
                        assert!(err.to_string().contains("already active on another thread"));
                        assert!(other.request());
                        assert!(other.check().is_err());
                    })
                    .join()
                    .unwrap();
            });
            // A clone can observe the interrupt without consuming the owner's delivery.
            assert!(handle.hook().is_err());
            assert!(handle.is_requested());
            Ok(())
        });
        assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
        assert!(!handle.request());
        assert!(handle.run(|| Ok(())).is_ok());
    }

    #[test]
    fn a_caught_vm_interrupt_can_be_delivered_again() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        handle.install_vm_hook(&lua);
        let sender = handle.clone();
        lua.globals().set(
            "request",
            lua.create_function(move |_, ()| Ok(sender.request()))?,
        )?;
        let result = handle.run(|| {
            lua.load(
                r#"
            local function spin()
                assert(request())
                local deadline = os.clock() + 0.2
                while os.clock() < deadline do end
            end
            assert(not pcall(spin), "missed the first interrupt")
            assert(not pcall(spin), "missed the second interrupt")
            completed = true
        "#,
            )
            .exec()
        });
        assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
        assert!(lua.globals().get::<bool>("completed")?);
        Ok(())
    }
}
