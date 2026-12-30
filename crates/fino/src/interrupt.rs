//! Cooperative interruption, independent of signals or terminal ownership.
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

pub(crate) mod wake;

const REQUESTED: u64 = 1;
const PENDING: u64 = 2;
const GENERATION_STEP: u64 = 4;
const DEADLINE_HOOK_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Default)]
struct State {
    owner: Mutex<Owner>,
    // Zero when idle. The upper bits identify the operation, the lower bits
    // record sticky cancellation and a request still to be delivered.
    active: AtomicU64,
    // Wakes an event loop that sleeps while the operation waits.
    loop_wake: wake::LoopWake,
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

/// The effective operation deadline expired.
#[derive(Debug)]
pub struct DeadlineExceeded;

impl fmt::Display for DeadlineExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("evaluation deadline exceeded")
    }
}
impl std::error::Error for DeadlineExceeded {}

struct Deadline {
    at: Instant,
    delivered: Cell<Option<Instant>>,
}

impl Deadline {
    fn expired_at(&self, now: Instant, hook: bool) -> bool {
        if now < self.at {
            return false;
        }
        let last = self.delivered.get();
        if hook
            && last.is_some_and(|last| now.saturating_duration_since(last) < DEADLINE_HOOK_INTERVAL)
        {
            return false;
        }
        if hook || last.is_none() {
            self.delivered.set(Some(now));
        }
        true
    }
}

struct Active {
    handle: InterruptHandle,
    deadline: Option<Rc<Deadline>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

impl InterruptHandle {
    pub(crate) fn active() -> Option<Self> {
        ACTIVE.with_borrow(|active| active.as_ref().map(|active| active.handle.clone()))
    }

    pub(crate) fn check_active() -> mlua::Result<()> {
        if let Some(handle) = Self::active() {
            handle.check()?;
        }
        Ok(())
    }

    /// Returns whether an active operation was observed, not proof it has stopped.
    /// This method uses only atomics and one `write` to a descriptor the
    /// handle owns, and is safe to call from a signal handler.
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
                Ok(_) => {
                    self.0.loop_wake.signal();
                    return true;
                }
                Err(current) => state = current,
            }
        }
        false
    }

    /// What an event loop watches to learn of a request while it sleeps.
    pub(crate) fn loop_wake(&self) -> &wake::LoopWake {
        &self.0.loop_wake
    }

    pub fn is_requested(&self) -> bool {
        self.0.active.load(Ordering::Acquire) & REQUESTED != 0
    }

    /// The effective monotonic deadline of the operation on this thread.
    pub fn active_deadline() -> Option<Instant> {
        ACTIVE.with_borrow(|active| {
            active
                .as_ref()?
                .deadline
                .as_ref()
                .map(|deadline| deadline.at)
        })
    }

    pub(crate) fn bound_wait(wait: Duration) -> Duration {
        Self::active_deadline().map_or(wait, |deadline| {
            wait.min(deadline.saturating_duration_since(Instant::now()))
        })
    }

    fn check_deadline(hook: bool) -> mlua::Result<()> {
        let expired = ACTIVE.with_borrow(|active| {
            active
                .as_ref()
                .and_then(|active| active.deadline.as_deref())
                .is_some_and(|deadline| deadline.expired_at(Instant::now(), hook))
        });
        if expired {
            Err(mlua::Error::external(DeadlineExceeded))
        } else {
            Ok(())
        }
    }

    /// Check interruption and the caller's deadline in a cooperative callback.
    pub fn check(&self) -> mlua::Result<()> {
        let state = self.0.active.load(Ordering::Acquire);
        if state & REQUESTED != 0 {
            self.take_pending(state);
            Err(mlua::Error::external(Interrupted))
        } else {
            Self::check_deadline(false)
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
        // Leave time for error unwinding, then redeliver if Lua caught the
        // timeout and kept evaluating. Native checkpoints stay sticky.
        Self::check_deadline(true)?;
        Ok(mlua::VmState::Continue)
    }

    // Let Luau unwind without raising the same error twice. If the script
    // catches that error, a later request will set PENDING again.
    fn take_pending(&self, state: u64) -> bool {
        state & PENDING != 0 && self.clear_pending_on_owner(state)
    }

    // Most VM safepoints see no request. Only a pending request needs the owner lock.
    #[cold]
    fn clear_pending_on_owner(&self, state: u64) -> bool {
        self.0.owner.lock().unwrap().thread == Some(thread::current().id())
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
        self.run_operation(None, f)
    }

    /// Run a cancellable operation bounded by a monotonic deadline.
    /// Nested operations inherit the earliest deadline on the calling thread.
    pub fn run_until<T>(
        &self,
        deadline: Instant,
        f: impl FnOnce() -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        self.run_operation(Some(deadline), || {
            self.check()?;
            f()
        })
    }

    fn run_operation<T>(
        &self,
        deadline: Option<Instant>,
        f: impl FnOnce() -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let operation = self.enter(deadline)?;
        let result = f()?;
        operation.finish()?;
        Ok(result)
    }

    fn enter(&self, deadline: Option<Instant>) -> mlua::Result<Operation> {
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
        let previous = ACTIVE.with_borrow_mut(|active| {
            let inherited = active.as_ref().and_then(|active| active.deadline.clone());
            let deadline = match deadline {
                Some(at) if inherited.as_ref().is_none_or(|parent| at < parent.at) => {
                    Some(Rc::new(Deadline {
                        at,
                        delivered: Cell::new(None),
                    }))
                }
                _ => inherited,
            };
            active.replace(Active {
                handle: self.clone(),
                deadline,
            })
        });
        Ok(Operation {
            handle: self.clone(),
            previous,
            owns,
        })
    }
}

struct Operation {
    handle: InterruptHandle,
    previous: Option<Active>,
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
        InterruptHandle::check_deadline(false)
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
        let operation = handle.enter(None).unwrap();
        handle.check().unwrap();
        assert!(handle.request());
        let error = operation.finish().unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        assert!(!handle.request());
        drop(operation);

        let operation = handle.enter(None).unwrap();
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
    fn nested_deadlines_keep_the_earliest_and_restore_the_caller() -> mlua::Result<()> {
        let handle = InterruptHandle::default();
        let other = InterruptHandle::default();
        let outer = Instant::now() + Duration::from_secs(60);
        let earlier = outer - Duration::from_secs(30);
        handle.run_until(outer, || {
            assert_eq!(InterruptHandle::active_deadline(), Some(outer));
            other.run_until(outer + Duration::from_secs(60), || {
                assert_eq!(InterruptHandle::active_deadline(), Some(outer));
                Ok(())
            })?;
            handle.run_until(earlier, || {
                other.run(|| {
                    assert_eq!(InterruptHandle::active_deadline(), Some(earlier));
                    Ok(())
                })
            })?;
            let error = handle
                .run_until::<()>(Instant::now(), || panic!("expired callback ran"))
                .unwrap_err();
            assert!(
                error.downcast_ref::<DeadlineExceeded>().is_some(),
                "{error}"
            );
            assert_eq!(InterruptHandle::active_deadline(), Some(outer));
            Ok(())
        })?;
        assert_eq!(InterruptHandle::active_deadline(), None);
        assert!(handle.run(|| Ok(())).is_ok());
        Ok(())
    }

    #[test]
    fn deadline_delivery_leaves_time_to_unwind_and_rearms_the_hook() {
        let at = Instant::now();
        let deadline = Deadline {
            at,
            delivered: Cell::new(None),
        };
        assert!(deadline.expired_at(at, true));
        assert!(!deadline.expired_at(at, true));
        assert!(deadline.expired_at(at + DEADLINE_HOOK_INTERVAL / 2, false));
        assert!(!deadline.expired_at(at + DEADLINE_HOOK_INTERVAL / 2, true));
        assert!(deadline.expired_at(at + DEADLINE_HOOK_INTERVAL, true));

        let handle = InterruptHandle::default();
        let operation = handle.enter(Some(at)).unwrap();
        let error = operation.finish().unwrap_err();
        assert!(error.downcast_ref::<DeadlineExceeded>().is_some());
        drop(operation);
        assert!(matches!(handle.hook(), Ok(mlua::VmState::Continue)));
    }

    #[test]
    fn an_interrupt_takes_precedence_at_an_expired_deadline() {
        let handle = InterruptHandle::default();
        let operation = handle.enter(Some(Instant::now())).unwrap();
        assert!(handle.request());
        assert!(
            handle
                .hook()
                .err()
                .unwrap()
                .downcast_ref::<Interrupted>()
                .is_some()
        );
        assert!(
            operation
                .finish()
                .unwrap_err()
                .downcast_ref::<Interrupted>()
                .is_some()
        );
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
