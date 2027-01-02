//! Cooperative interruption, independent of signals or terminal ownership.
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    fmt, hint, ptr,
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

use crate::{ScriptExit, event_loop::SleepWaker, stdlib};

pub(crate) mod wake;

const REQUESTED: u64 = 1;
const PENDING: u64 = 2;
const EXITING: u64 = 4;
const ENDING: u64 = 8;
const GENERATION_STEP: u64 = 16;
const DEADLINE_HOOK_INTERVAL: Duration = Duration::from_millis(25);
// Once a deadline has expired, the timer keeps waking the VM this often so a
// caught expiry is raised again after DEADLINE_HOOK_INTERVAL.
const DEADLINE_WAKE_INTERVAL: Duration = Duration::from_millis(5);
const VM_HOOK_KEY: &str = "fino::interrupt_hook";

#[derive(Default)]
struct State {
    owner: Mutex<Owner>,
    // Zero when idle. The upper bits identify the operation, the lower bits
    // record sticky cancellation, a request still to be delivered, a script
    // that has asked to exit, and a host that is about to end.
    active: AtomicU64,
    // Wakes an event loop that sleeps while the operation waits.
    loop_wake: wake::LoopWake,
}

#[derive(Default)]
struct Owner {
    thread: Option<ThreadId>,
    generation: u64,
    exit: Option<ScriptExit>,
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
    // Input was handed to the script before the deadline, and an error could
    // lose it. The first safepoint after the deadline then starts the interval
    // below instead of raising, and a body that returns before the expiry is
    // raised returns its values.
    handed: Cell<bool>,
    // The deadline of the caller, which is the later one.
    parent: Option<Rc<Deadline>>,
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
        if hook && last.is_none() && self.handed.get() {
            return false;
        }
        self.handed.set(false);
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
    /// This method is safe to call from a signal handler: it uses atomics
    /// and at most one non-blocking `write` to a descriptor the handle owns,
    /// takes no lock, allocates nothing and leaves `errno` as it found it.
    pub fn request(&self) -> bool {
        self.post(REQUESTED | PENDING)
    }

    /// Like [`Self::request`], for a host that is about to end. The VM raises
    /// the interruption again at every later safepoint of the operation, so a
    /// script that catches it in a loop stops too. The shipped modules are
    /// left to restore their own state.
    pub fn request_end(&self) -> bool {
        self.post(REQUESTED | PENDING | ENDING)
    }

    /// Record `bits` on the active operation and wake its VMs.
    fn post(&self, bits: u64) -> bool {
        let start = self.0.active.load(Ordering::Acquire);
        if start == 0 {
            return false;
        }
        // If the observed operation finished, a delayed request must never
        // interrupt the next one. The handler does not acquire the owner lock.
        // Recording the request and then waking the VM is one half of a
        // handshake with the VM's callback, which clears its wake and then
        // reads the request. Both halves need sequentially consistent
        // ordering, or each side can miss the other's write.
        let mut state = start;
        while state / GENERATION_STEP == start / GENERATION_STEP {
            // The script has the interruption already, so ending adds no
            // delivery of its own. That one would also be raised in a shipped
            // module, which the ending passes over.
            let received = state & (REQUESTED | PENDING) == REQUESTED;
            let adds = if bits & ENDING != 0 && received {
                bits & !PENDING
            } else {
                bits
            };
            match self.0.active.compare_exchange_weak(
                state,
                state | adds,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    // A busy VM sees its callback at the next safepoint. A
                    // VM asleep in its event loop sees a readable descriptor.
                    wake_vms(Arc::as_ptr(&self.0));
                    self.0.loop_wake.signal();
                    return true;
                }
                Err(current) => state = current,
            }
        }
        false
    }

    /// What an event loop watches to learn of a request while it sleeps.
    #[cfg(all(unix, feature = "host"))]
    pub(crate) fn loop_wake(&self) -> &wake::LoopWake {
        &self.0.loop_wake
    }

    pub fn is_requested(&self) -> bool {
        self.0.active.load(Ordering::Acquire) & REQUESTED != 0
    }

    /// Whether [`Self::check`] is certain to pass: no exit or interrupt is
    /// pending and the operation on this thread has no deadline. A caller on
    /// a hot path asks this first and leaves the rest to `check`.
    pub(crate) fn is_quiet(&self) -> bool {
        self.0.active.load(Ordering::Acquire) & (REQUESTED | EXITING) == 0
            && ACTIVE.with_borrow(|active| {
                active
                    .as_ref()
                    .is_none_or(|active| active.deadline.is_none())
            })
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

    /// Say that a read took input that is lost unless the script receives it.
    /// The call that read it has checked the deadline. When the deadline passes
    /// later, Luau code gets [`DEADLINE_HOOK_INTERVAL`] from its next safepoint
    /// to store or return the input. A native check still raises at once.
    #[doc(hidden)]
    pub fn hand_over() {
        ACTIVE.with_borrow(|active| {
            let mut next = active.as_ref().and_then(|active| active.deadline.as_ref());
            while let Some(deadline) = next {
                deadline.handed.set(true);
                next = deadline.parent.as_ref();
            }
        });
    }

    /// Check the deadline of an operation that has its result.
    fn check_returned() -> mlua::Result<()> {
        let handed = ACTIVE.with_borrow(|active| {
            active
                .as_ref()
                .and_then(|active| active.deadline.as_deref())
                .is_some_and(|deadline| deadline.handed.get())
        });
        if handed {
            Ok(())
        } else {
            Self::check_deadline(false)
        }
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

    /// Record that the script asked to exit and return the error to raise.
    /// The first exit of an operation is kept. An operation that is already
    /// interrupted stays interrupted.
    pub(crate) fn exit(&self, exit: ScriptExit) -> mlua::Error {
        let mut owner = self.0.owner.lock().unwrap();
        if owner.thread != Some(thread::current().id()) {
            // The host called the VM outside an operation. Only the error carries the exit.
            return mlua::Error::external(exit);
        }
        if self.is_requested() {
            return mlua::Error::external(Interrupted);
        }
        let exit = owner.exit.get_or_insert(exit).clone();
        // Wake the VM as a request does, so its next safepoint raises the exit again.
        self.post(EXITING);
        mlua::Error::external(exit)
    }

    fn is_exiting(&self) -> bool {
        self.0.active.load(Ordering::SeqCst) & EXITING != 0
    }

    fn is_ending(&self) -> bool {
        self.0.active.load(Ordering::SeqCst) & ENDING != 0
    }

    fn check_exit(&self) -> mlua::Result<()> {
        if self.is_exiting()
            && let Some(exit) = &self.0.owner.lock().unwrap().exit
        {
            return Err(mlua::Error::external(exit.clone()));
        }
        Ok(())
    }

    /// Take the exit a script asked for in the current operation. The
    /// operation can then run more code. A host that calls several scripts in
    /// one [`Self::run`] uses this to end only the script that asked. Returns
    /// nothing on a thread that does not run the operation.
    pub fn take_exit(&self) -> Option<ScriptExit> {
        let mut owner = self.0.owner.lock().unwrap();
        if owner.thread != Some(thread::current().id()) {
            return None;
        }
        self.0.active.fetch_and(!EXITING, Ordering::AcqRel);
        owner.exit.take()
    }

    /// Check a script's exit, interruption and the caller's deadline in a cooperative callback.
    pub fn check(&self) -> mlua::Result<()> {
        self.check_requests()?;
        Self::check_deadline(false)
    }

    fn check_requests(&self) -> mlua::Result<()> {
        self.check_exit()?;
        let state = self.0.active.load(Ordering::Acquire);
        if state & REQUESTED != 0 {
            self.take_pending(state);
            return Err(mlua::Error::external(Interrupted));
        }
        Ok(())
    }

    /// Connect this handle to an owned VM. An embedding application can keep
    /// its existing interrupt hook and use the handle for process calls only.
    ///
    /// The VM's interrupt callback stays unset while nothing is due, so Luau
    /// safepoints cost one pointer test. A request for this handle and the
    /// deadline timer set the callback, and its next call clears it again. A
    /// script's exit and [`Self::request_end`] set it too, and it stays set
    /// until the operation ends or the host takes the exit.
    /// Replacing or removing the VM's interrupt through mlua disconnects the
    /// handle. To remove it while another thread may still request an
    /// interrupt or a deadline may expire, call [`Self::remove_vm_hook`].
    pub fn install_vm_hook(&self, lua: &mlua::Lua) {
        let vm = Arc::new(VmHook::default());
        let handle = self.clone();
        let hook = VmHookGuard(vm.clone());
        lua.set_interrupt(move |lua| {
            // Clear the callback before reading what is pending. Without the
            // timer, keep it set so an active deadline is polled as before.
            // Also keep it set for an exit or an ending host, which every
            // safepoint raises.
            if !(handle.is_exiting()
                || handle.is_ending()
                || timer_unavailable() && Self::active_deadline().is_some())
            {
                #[cfg(test)]
                {
                    tests::queue_slow_stores();
                    tests::run_before_disarm();
                }
                hook.0.disarm();
                // An exit or an ending host that arrived since the check
                // above may have woken this VM before the slot was cleared.
                if handle.is_exiting() || handle.is_ending() {
                    hook.0.wake();
                }
            }
            handle.hook(lua)
        });
        // Luau frees the callback slot when the VM closes. A value in its
        // registry is collected before that, which detaches the slot in time.
        // Without that guarantee the callback stays set and polls as before.
        let guard = lua
            .create_any_userdata(VmHookGuard(vm.clone()))
            .and_then(|guard| lua.set_named_registry_value(VM_HOOK_KEY, guard));
        if guard.is_ok() {
            vm.attach(lua, Arc::as_ptr(&self.0));
            // A request or exit made before the VM was connected is still to be
            // delivered. Without the timer, so is a deadline already running.
            if self.0.active.load(Ordering::SeqCst) & (PENDING | EXITING | ENDING) != 0
                || timer_unavailable() && Self::active_deadline().is_some()
            {
                vm.wake();
            }
        }
    }

    /// Disconnect this handle from a VM and remove the VM's interrupt
    /// callback. Does nothing unless [`Self::install_vm_hook`] connected this
    /// handle to the VM and that callback is still in place.
    ///
    /// `mlua::Lua::remove_interrupt` forgets the callback a moment before the
    /// handle is disconnected. A request or an expired deadline that wakes
    /// the VM in that moment makes mlua panic at the VM's next safepoint.
    /// This method disconnects the handle first.
    pub fn remove_vm_hook(&self, lua: &mlua::Lua) {
        let Ok(guard) = lua.named_registry_value::<mlua::AnyUserData>(VM_HOOK_KEY) else {
            return;
        };
        let Ok(guard) = guard.borrow::<VmHookGuard>() else {
            return;
        };
        let connected = guard.0.owner.load(Ordering::Acquire).cast_const() == Arc::as_ptr(&self.0);
        if connected && guard.0.detach() {
            lua.remove_interrupt();
        }
    }

    fn hook(&self, lua: &mlua::Lua) -> mlua::Result<mlua::VmState> {
        // Raise a script's exit again at every safepoint, so a function that
        // caught it stops at its next call, loop step or return. A shipped
        // module that catches an error is left to restore its own state. It
        // may handle the error, so this check applies again in its caller.
        // An ending host does the same with the interruption.
        if (self.is_exiting() || self.is_ending()) && !stdlib::is_running(lua) {
            if self.is_ending() {
                // This is the delivery of a request not yet received. A second
                // one would reach a shipped module that is releasing a scope.
                self.take_pending(self.0.active.load(Ordering::SeqCst));
                return Err(mlua::Error::external(Interrupted));
            }
            self.check_exit()?;
        }
        // The callback has cleared its wake. See `request` for the ordering.
        if self.take_pending(self.0.active.load(Ordering::SeqCst)) {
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
        let owner = self.0.owner.lock().unwrap();
        if owner.thread != Some(thread::current().id()) {
            return false;
        }
        // Another signal can add its bits between the read of `state` and the
        // exchange. The request is taken all the same, or it would be raised
        // a second time.
        let mut current = state;
        while current / GENERATION_STEP == state / GENERATION_STEP && current & PENDING != 0 {
            match self.0.active.compare_exchange_weak(
                current,
                current & !PENDING,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
        false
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
        let result = f();
        // An exit replaces a successful return and any later error.
        self.check_exit()?;
        let result = result?;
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
            owner.exit = None;
            self.0.active.store(owner.generation, Ordering::Release);
        } else if owner.thread != Some(thread) {
            return Err(mlua::Error::runtime(
                "interrupt handle already active on another thread",
            ));
        }
        let mut alarm = None;
        let previous = ACTIVE.with_borrow_mut(|active| {
            let inherited = active.as_ref().and_then(|active| active.deadline.clone());
            let deadline = match deadline {
                Some(at) if inherited.as_ref().is_none_or(|parent| at < parent.at) => {
                    // An inherited deadline already has its caller's alarm.
                    alarm = Some(at);
                    Some(Rc::new(Deadline {
                        at,
                        delivered: Cell::new(None),
                        handed: Cell::new(false),
                        parent: inherited,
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
            _alarm: alarm.map(Alarm::set),
        })
    }
}

struct Operation {
    handle: InterruptHandle,
    previous: Option<Active>,
    owns: bool,
    // Declared last: the timer stops waking VMs and the thread's event loop
    // once the scope is restored.
    _alarm: Option<Alarm>,
}

impl Operation {
    fn finish(&self) -> mlua::Result<()> {
        if !self.owns {
            self.handle.check_requests()?;
            return InterruptHandle::check_returned();
        }
        // Settle the last request and close the signal handler's active
        // operation in one step. Drop releases ownership afterward.
        let state = self.handle.0.active.swap(0, Ordering::AcqRel);
        if state & REQUESTED != 0 {
            return Err(mlua::Error::external(Interrupted));
        }
        InterruptHandle::check_returned()
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        ACTIVE.set(self.previous.take());
        if self.owns {
            let mut owner = self.handle.0.owner.lock().unwrap();
            self.handle.0.active.store(0, Ordering::Release);
            owner.thread = None;
            owner.exit = None;
        }
    }
}

/// One VM's interrupt callback slot. A signal handler or the deadline timer
/// stores the callback there, and the VM calls it at its next safepoint.
#[derive(Default)]
struct VmHook {
    // Address of `lua_callbacks(L)->interrupt`. Null before the VM is
    // attached and from the moment its callback or state goes away.
    slot: AtomicPtr<AtomicPtr<c_void>>,
    // mlua's entry point, which runs the closure given to `set_interrupt`.
    callback: AtomicPtr<c_void>,
    // The handle whose requests wake this VM. Only compared, never read through.
    owner: AtomicPtr<State>,
    // Wakers currently between loading `slot` and storing through it.
    waking: AtomicUsize,
    listed: AtomicBool,
}

// Hooks of live VMs. A signal handler walks this list, so nodes are only
// ever added and are reused once their hook has been detached.
struct VmHookNode {
    hook: AtomicPtr<VmHook>,
    waking: AtomicUsize,
    next: AtomicPtr<VmHookNode>,
}

static VM_HOOKS: AtomicPtr<VmHookNode> = AtomicPtr::new(ptr::null_mut());

impl VmHook {
    fn attach(self: &Arc<Self>, lua: &mlua::Lua, owner: *const State) {
        let mut slot = ptr::null_mut::<AtomicPtr<c_void>>();
        // SAFETY: the closure reads one address from the VM's callback table.
        // It calls nothing that can raise a Luau error or unwind.
        let located = unsafe {
            lua.exec_raw::<()>((), |state| {
                slot = (&raw mut (*mlua::ffi::lua_callbacks(state)).interrupt).cast();
            })
        };
        if located.is_err() || slot.is_null() {
            return;
        }
        // SAFETY: the VM is alive and `Option<extern fn>` is one nullable
        // pointer. Luau reads the slot with a plain load at each safepoint,
        // so a store from another thread is seen at this or the next one.
        // Upstream's own CLI sets this field from its signal handler.
        let callback = unsafe { (*slot).swap(ptr::null_mut(), Ordering::AcqRel) };
        if callback.is_null() {
            return;
        }
        self.callback.store(callback, Ordering::Release);
        self.owner.store(owner.cast_mut(), Ordering::Release);
        self.slot.store(slot, Ordering::SeqCst);
        self.list();
    }

    fn list(self: &Arc<Self>) {
        let hook = Arc::as_ptr(self).cast_mut();
        let mut node = VM_HOOKS.load(Ordering::Acquire);
        // SAFETY: nodes are leaked and stay valid for the process lifetime.
        while let Some(free) = unsafe { node.as_ref() } {
            if free
                .hook
                .compare_exchange(ptr::null_mut(), hook, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
            {
                self.listed.store(true, Ordering::Release);
                return;
            }
            node = free.next.load(Ordering::Acquire);
        }
        let node = Box::leak(Box::new(VmHookNode {
            hook: AtomicPtr::new(hook),
            waking: AtomicUsize::new(0),
            next: AtomicPtr::new(VM_HOOKS.load(Ordering::Acquire)),
        }));
        while let Err(head) = VM_HOOKS.compare_exchange_weak(
            node.next.load(Ordering::Relaxed),
            node,
            Ordering::SeqCst,
            Ordering::Acquire,
        ) {
            node.next.store(head, Ordering::Relaxed);
        }
        self.listed.store(true, Ordering::Release);
    }

    /// Ask the VM to call back at its next safepoint. Uses only atomics.
    fn wake(&self) {
        self.waking.fetch_add(1, Ordering::SeqCst);
        let slot = self.slot.load(Ordering::SeqCst);
        if !slot.is_null() {
            // SAFETY: `detach` clears `slot` and then waits for `waking` to
            // reach zero before the VM can free the callback table.
            unsafe { (*slot).store(self.callback.load(Ordering::Acquire), Ordering::SeqCst) };
        }
        self.waking.fetch_sub(1, Ordering::SeqCst);
    }

    /// Called by the VM thread inside the callback, before it reads what is
    /// pending. The swap completes before that read, so a waker either set
    /// the slot first and its request is read now, or sets it afterwards and
    /// the callback runs again at the next safepoint.
    fn disarm(&self) {
        let slot = self.slot.load(Ordering::Acquire);
        if !slot.is_null() {
            // SAFETY: the VM is running this callback, so its slot is alive.
            unsafe { (*slot).swap(ptr::null_mut(), Ordering::SeqCst) };
        }
    }

    /// Forget the VM's slot. On return no waker can still write through it.
    /// Returns whether the slot was still attached.
    fn detach(&self) -> bool {
        let attached = !self.slot.swap(ptr::null_mut(), Ordering::SeqCst).is_null();
        while self.waking.load(Ordering::SeqCst) != 0 {
            hint::spin_loop();
        }
        if !self.listed.swap(false, Ordering::AcqRel) {
            return attached;
        }
        let hook = ptr::from_ref(self).cast_mut();
        let mut node = VM_HOOKS.load(Ordering::Acquire);
        // SAFETY: nodes are leaked and stay valid for the process lifetime.
        while let Some(listed) = unsafe { node.as_ref() } {
            if listed
                .hook
                .compare_exchange(hook, ptr::null_mut(), Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
            {
                // The hook may be freed once no list walker still holds it.
                while listed.waking.load(Ordering::SeqCst) != 0 {
                    hint::spin_loop();
                }
                break;
            }
            node = listed.next.load(Ordering::Acquire);
        }
        attached
    }
}

impl Drop for VmHook {
    fn drop(&mut self) {
        self.detach();
    }
}

// Dropped with the closure when mlua replaces or removes the interrupt, and
// with the registry value when the VM closes. Whichever comes first detaches.
struct VmHookGuard(Arc<VmHook>);

impl Drop for VmHookGuard {
    fn drop(&mut self) {
        self.0.detach();
    }
}

/// Wake the VMs connected to `owner`, or every connected VM when it is null.
/// Called from signal handlers: atomics only, no locks and no allocation.
fn wake_vms(owner: *const State) {
    // A VM being connected lists its hook and then reads the request, so
    // this load follows the request under the same ordering.
    let mut node = VM_HOOKS.load(Ordering::SeqCst);
    // SAFETY: nodes are leaked and stay valid for the process lifetime.
    while let Some(listed) = unsafe { node.as_ref() } {
        listed.waking.fetch_add(1, Ordering::SeqCst);
        // SAFETY: `detach` unlists the hook and waits for `waking` to reach
        // zero before the hook can be freed.
        if let Some(hook) = unsafe { listed.hook.load(Ordering::SeqCst).as_ref() }
            && (owner.is_null() || hook.owner.load(Ordering::Acquire).cast_const() == owner)
        {
            hook.wake();
        }
        listed.waking.fetch_sub(1, Ordering::SeqCst);
        node = listed.next.load(Ordering::Acquire);
    }
}

/// Wakes connected VMs when a deadline expires, so busy Luau pays nothing
/// for a deadline until then. It also ends the sleep of the event loop on the
/// deadline's own thread, which may be waiting there instead of running Luau.
struct Timer {
    alarms: Mutex<Alarms>,
    changed: Condvar,
}

#[derive(Default)]
struct Alarms {
    due: Vec<Due>,
    last: u64,
    // The time the timer thread sleeps until. None while it waits for an alarm.
    waking_at: Option<Instant>,
}

struct Due {
    id: u64,
    at: Instant,
    // The event loop of the thread that set the alarm, now or once it has one.
    sleeper: Option<SleepWaker>,
}

// Set if the timer thread could not start. VMs then poll active deadlines.
static TIMER_UNAVAILABLE: AtomicBool = AtomicBool::new(false);

fn timer_unavailable() -> bool {
    #[cfg(test)]
    if tests::WITHOUT_TIMER.get() {
        return true;
    }
    TIMER_UNAVAILABLE.load(Ordering::Relaxed)
}

impl Timer {
    fn get() -> &'static Self {
        static TIMER: OnceLock<Timer> = OnceLock::new();
        static STARTED: OnceLock<()> = OnceLock::new();
        let timer = TIMER.get_or_init(|| Self {
            alarms: Mutex::default(),
            changed: Condvar::new(),
        });
        STARTED.get_or_init(|| {
            let started = thread::Builder::new()
                .name("fino-deadline".to_owned())
                .spawn(move || timer.run());
            if started.is_err() {
                TIMER_UNAVAILABLE.store(true, Ordering::Relaxed);
            }
        });
        timer
    }

    fn run(&self) {
        let mut alarms = self.alarms.lock().unwrap();
        loop {
            let now = Instant::now();
            let mut expired = false;
            for alarm in &mut alarms.due {
                if alarm.at <= now {
                    alarm.at = now + DEADLINE_WAKE_INTERVAL;
                    expired = true;
                    // The loop bounds its own sleep by the deadline as well.
                    // This wake covers a caller that did not, and it repeats
                    // with the alarm, so one that races the loop falling
                    // asleep is followed by the next.
                    if let Some(sleeper) = &alarm.sleeper {
                        sleeper.wake();
                    }
                }
            }
            if expired {
                // The deadline belongs to a thread, whichever handle its VM uses.
                wake_vms(ptr::null());
            }
            let next = alarms.due.iter().map(|alarm| alarm.at).min();
            alarms.waking_at = next;
            alarms = match next {
                Some(at) => {
                    let wait = at.saturating_duration_since(now);
                    self.changed.wait_timeout(alarms, wait).unwrap().0
                }
                None => self.changed.wait(alarms).unwrap(),
            };
        }
    }
}

/// A deadline registered with the timer for as long as its scope is active.
struct Alarm(u64);

impl Alarm {
    fn set(at: Instant) -> Self {
        let timer = Timer::get();
        if timer_unavailable() {
            // Nothing will come for this deadline, so connected VMs poll it.
            wake_vms(ptr::null());
            return Self(0);
        }
        let sleeper = SleepWaker::current();
        let mut alarms = timer.alarms.lock().unwrap();
        alarms.last += 1;
        let id = alarms.last;
        alarms.due.push(Due { id, at, sleeper });
        if alarms.waking_at.is_none_or(|waking_at| at < waking_at) {
            alarms.waking_at = Some(at);
            timer.changed.notify_one();
        }
        Self(id)
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        // The timer may wake once more for this alarm and find nothing due.
        let mut alarms = Timer::get().alarms.lock().unwrap();
        alarms.due.retain(|alarm| alarm.id != self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        // Makes this thread behave as if the timer thread had failed to start.
        pub(super) static WITHOUT_TIMER: Cell<bool> = const { Cell::new(false) };
        static SLOW_STORES: RefCell<(Vec<u8>, usize)> = const { RefCell::new((Vec::new(), 0)) };
    }

    thread_local! {
        static BEFORE_DISARM: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    /// Runs what a test placed between the callback's read of the state and
    /// its clearing of the slot, where a signal can land.
    pub(super) fn run_before_disarm() {
        if let Some(run) = BEFORE_DISARM.take() {
            run();
        }
    }

    #[test]
    fn an_ending_that_races_the_disarm_still_reaches_the_script() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        handle.install_vm_hook(&lua);
        // Requested and armed from inside the `pcall`, so the script catches
        // the first delivery, which is the one the ending races. A callback
        // that another test's wake started before then finds nothing armed.
        let request = lua.create_function({
            let handle = handle.clone();
            move |_, ()| {
                assert!(handle.request());
                let ending = handle.clone();
                BEFORE_DISARM.set(Some(Box::new(move || assert!(ending.request_end()))));
                Ok(())
            }
        })?;
        let chunk: mlua::Function = lua
            .load(
                r#"
            local state, request = ...
            state.caught = not pcall(function() request() while true do end end)
            for _ = 1, 100 do end
            state.went_on = true
        "#,
            )
            .into_function()?;
        let state = lua.create_table()?;
        let result = handle.run(|| chunk.call::<()>((&state, request)));
        assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
        assert!(state.raw_get::<bool>("caught")?);
        assert!(!state.contains_key("went_on")?);
        Ok(())
    }

    #[test]
    fn a_request_is_taken_when_a_later_signal_changes_the_state_first() {
        let handle = InterruptHandle::default();
        let _ = handle.run(|| {
            assert!(handle.request());
            let seen = handle.0.active.load(Ordering::SeqCst);
            assert!(handle.request_end());
            assert!(handle.take_pending(seen));
            assert_eq!(handle.0.active.load(Ordering::SeqCst) & PENDING, 0);
            Ok(())
        });
    }

    // Writes that miss the cache sit in the processor's store buffer for a
    // while, and a later plain store waits behind them while later loads run
    // ahead. A test fills the buffer here to hold that state open.
    pub(super) fn queue_slow_stores() {
        SLOW_STORES.with_borrow_mut(|(memory, at)| {
            if memory.is_empty() {
                return;
            }
            for _ in 0..48 {
                *at = at.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let index = (*at >> 16) % memory.len();
                memory[index] = 1;
            }
        });
    }

    /// A function of a shipped module and one of a script. Both pass
    /// safepoints, where an ending host raises.
    fn shipped_and_own(lua: &mlua::Lua) -> mlua::Result<(mlua::Function, mlua::Function)> {
        const SOURCE: &str = "return function() local i = 0 while i < 3 do i += 1 end end";
        let environment = lua.create_table()?;
        stdlib::mark_environment(lua, &environment)?;
        let shipped = lua.load(SOURCE).set_environment(environment).eval()?;
        Ok((shipped, lua.load(SOURCE).eval()?))
    }

    #[test]
    fn ending_after_a_received_interruption_passes_over_shipped_modules() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        handle.install_vm_hook(&lua);
        let (shipped, own) = shipped_and_own(&lua)?;
        let ended = handle.run(|| {
            assert!(handle.request());
            assert!(handle.check().is_err());
            assert!(handle.request_end());
            assert_eq!(handle.0.active.load(Ordering::SeqCst) & PENDING, 0);
            shipped
                .call::<()>(())
                .expect("not raised in a shipped module");
            assert!(own.call::<()>(()).is_err());
            assert!(handle.check().is_err());
            Ok(())
        });
        assert!(ended.is_err());
        Ok(())
    }

    #[test]
    fn ending_raised_by_the_vm_is_not_delivered_again() -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        handle.install_vm_hook(&lua);
        let (shipped, own) = shipped_and_own(&lua)?;
        let ended = handle.run(|| {
            assert!(handle.request_end());
            assert!(own.call::<()>(()).is_err());
            shipped
                .call::<()>(())
                .expect("not raised in a shipped module");
            assert!(own.call::<()>(()).is_err());
            Ok(())
        });
        assert!(ended.is_err());
        Ok(())
    }

    #[cfg(all(unix, feature = "host"))]
    #[test]
    fn ending_after_a_received_interruption_wakes_a_sleeping_loop() {
        use std::{io::Read, os::unix::net::UnixStream};

        let handle = InterruptHandle::default();
        let watched = UnixStream::from(handle.loop_wake().descriptor().unwrap());
        let ended = handle.run(|| {
            assert!(handle.request());
            assert!(handle.check().is_err());
            handle.loop_wake().drain();
            assert!(handle.request_end());
            assert_eq!((&watched).read(&mut [0]).unwrap(), 1);
            Ok(())
        });
        assert!(ended.is_err());
    }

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
        let lua = mlua::Lua::new();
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
            assert!(handle.hook(&lua).is_err());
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
        let lua = mlua::Lua::new();
        let at = Instant::now();
        let deadline = Deadline {
            at,
            delivered: Cell::new(None),
            handed: Cell::new(false),
            parent: None,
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
        assert!(matches!(handle.hook(&lua), Ok(mlua::VmState::Continue)));
    }

    #[test]
    fn input_handed_over_in_time_reaches_the_script_after_the_deadline() -> mlua::Result<()> {
        let at = Instant::now();
        let deadline = Deadline {
            at,
            delivered: Cell::new(None),
            handed: Cell::new(true),
            parent: None,
        };
        // The interval starts at the first safepoint, however late it is.
        let first = at + DEADLINE_HOOK_INTERVAL * 10;
        assert!(!deadline.expired_at(first, true));
        assert!(!deadline.expired_at(first + DEADLINE_HOOK_INTERVAL / 2, true));
        assert!(deadline.handed.get());
        assert!(deadline.expired_at(first + DEADLINE_HOOK_INTERVAL, true));
        assert!(!deadline.handed.get());

        // A native check after the deadline raises, and the body is then late.
        deadline.handed.set(true);
        assert!(deadline.expired_at(first, false));
        assert!(!deadline.handed.get());

        let handle = InterruptHandle::default();
        let late = |hand_over: bool| {
            let soon = Instant::now() + Duration::from_millis(20);
            // Both deadlines have passed when the body returns.
            handle.run_until(soon + Duration::from_millis(1), || {
                handle.run_until(soon, || {
                    if hand_over {
                        InterruptHandle::hand_over();
                    }
                    thread::sleep(Duration::from_millis(40));
                    Ok("input")
                })
            })
        };
        assert_eq!(late(true)?, "input");
        assert!(
            late(false)
                .unwrap_err()
                .downcast_ref::<DeadlineExceeded>()
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn an_interrupt_takes_precedence_at_an_expired_deadline() {
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        let operation = handle.enter(Some(Instant::now())).unwrap();
        assert!(handle.request());
        assert!(
            handle
                .hook(&lua)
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
    fn the_first_of_an_interrupt_and_an_exit_ends_the_operation() {
        let handle = InterruptHandle::default();
        let exit = |status| ScriptExit::new(status, None);
        let result = handle.run::<()>(|| {
            let first = handle.exit(exit(3));
            assert!(handle.request());
            handle.exit(exit(4));
            thread::scope(|scope| {
                assert_eq!(scope.spawn(|| handle.take_exit()).join().unwrap(), None);
            });
            assert_eq!(ScriptExit::from_error(&first), Some(&exit(3)));
            Err(mlua::Error::runtime("later failure"))
        });
        let error = result.unwrap_err();
        assert_eq!(ScriptExit::from_error(&error), Some(&exit(3)), "{error}");

        let result = handle.run(|| {
            assert!(handle.request());
            assert!(handle.exit(exit(3)).downcast_ref::<Interrupted>().is_some());
            Ok(())
        });
        assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
        assert!(handle.run(|| Ok(())).is_ok());
    }

    #[test]
    fn a_pending_exit_or_interrupt_is_never_quiet() {
        let handle = InterruptHandle::default();
        let result = handle.run(|| {
            assert!(handle.is_quiet());
            handle.exit(ScriptExit::new(3, None));
            assert!(!handle.is_quiet());
            assert!(handle.check().is_err());
            handle.take_exit();
            assert!(handle.is_quiet());
            handle.check()?;
            assert!(handle.request());
            assert!(!handle.is_quiet());
            Ok(())
        });
        assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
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

    #[test]
    fn a_vm_connected_inside_a_deadline_polls_it_without_the_timer() {
        WITHOUT_TIMER.set(true);
        let handle = InterruptHandle::default();
        let completed = Cell::new(false);
        let result = handle.run_until(Instant::now() + Duration::from_millis(50), || {
            let lua = mlua::Lua::new();
            handle.install_vm_hook(&lua);
            lua.load("local stop = os.clock() + 5; while os.clock() < stop do end")
                .exec()?;
            completed.set(true);
            Ok(())
        });
        let error = result.unwrap_err();
        assert!(
            error.downcast_ref::<DeadlineExceeded>().is_some(),
            "{error}"
        );
        assert!(!completed.get(), "the loop ran past its deadline");
    }

    // The loop's caller gives it no bound here, so only the timer's wake can
    // end the sleep. One thread makes its loop before the deadline starts
    // and the other afterwards, when the alarm already holds the thread's
    // waker.
    #[test]
    #[cfg(feature = "host")]
    fn an_expired_deadline_ends_an_unbounded_sleep_in_the_event_loop() {
        for loop_first in [true, false] {
            let slept = thread::spawn(move || {
                let handle = InterruptHandle::default();
                let existing = loop_first.then(|| crate::event_loop::EventLoop::current().unwrap());
                let started = Instant::now();
                let result = handle.run_until(started + Duration::from_millis(60), || {
                    let event_loop = match &existing {
                        Some(event_loop) => event_loop.clone(),
                        None => crate::event_loop::EventLoop::current().unwrap(),
                    };
                    while Instant::now() < started + Duration::from_millis(60) {
                        event_loop.turn(Duration::from_secs(40), || false);
                    }
                    Ok(started.elapsed())
                });
                // The scope's exit check reports the deadline that passed.
                assert!(
                    result
                        .unwrap_err()
                        .downcast_ref::<DeadlineExceeded>()
                        .is_some()
                );
                started.elapsed()
            })
            .join()
            .unwrap();
            assert!(slept >= Duration::from_millis(60), "{slept:?}");
            assert!(
                slept < Duration::from_secs(30),
                "slept {slept:?} with the loop made first: {loop_first}"
            );
        }
    }

    // A request from another thread lands between the caller's check and
    // the loop's sleep in some trials. The descriptor it wrote to stays
    // readable until the loop drains it, so the sleep ends at once.
    #[cfg(unix)]
    #[test]
    #[cfg(feature = "host")]
    fn a_request_made_as_the_loop_falls_asleep_ends_the_sleep() {
        const TRIALS: u64 = 2_000;
        let handle = InterruptHandle::default();
        let event_loop = crate::event_loop::EventLoop::current().unwrap();
        let _watch = crate::event_loop::InterruptWatch::new(&handle).expect("a descriptor");
        let trial = Arc::new(AtomicU64::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let requester = thread::spawn({
            let (handle, trial, done) = (handle.clone(), trial.clone(), done.clone());
            move || {
                let mut random = 0x9E37_79B9_7F4A_7C15_u64;
                let mut seen = 0;
                while !done.load(Ordering::Relaxed) {
                    let current = trial.load(Ordering::SeqCst);
                    if current == seen {
                        hint::spin_loop();
                        continue;
                    }
                    seen = current;
                    random ^= random << 13;
                    random ^= random >> 7;
                    random ^= random << 17;
                    for step in 0..(random >> 16) % 4096 {
                        hint::black_box(step);
                    }
                    // The operation may have ended already in a late trial.
                    while !handle.request() && trial.load(Ordering::SeqCst) == seen {
                        hint::spin_loop();
                    }
                }
            }
        });
        for attempt in 0..TRIALS {
            let started = Instant::now();
            let result = handle.run(|| -> mlua::Result<()> {
                trial.fetch_add(1, Ordering::SeqCst);
                // What the task clock does: check, then sleep, and again.
                loop {
                    handle.check()?;
                    event_loop.turn(Duration::from_secs(40), || false);
                }
            });
            assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
            let slept = started.elapsed();
            if slept >= Duration::from_secs(30) {
                done.store(true, Ordering::Relaxed);
                panic!("the sleep of trial {attempt} took {slept:?}");
            }
        }
        done.store(true, Ordering::Relaxed);
        requester.join().unwrap();
    }

    // The callback clears its slot and then reads the request. A requester
    // records the request and then sets the slot. Each trial lines one
    // request up against a callback that a needless wake started, and then
    // stays quiet: a request lost between those steps leaves the loop with
    // nothing to stop it, and the loop reports that instead of spinning on.
    #[test]
    fn a_request_racing_a_needless_wake_is_never_lost() -> mlua::Result<()> {
        const TRIALS: u64 = 30_000;
        let lua = mlua::Lua::new();
        let handle = InterruptHandle::default();
        handle.install_vm_hook(&lua);
        SLOW_STORES.set((vec![1; 64 << 20], 0));
        // The trial whose loop is running, and the last trial whose request
        // has been recorded and its wake completed.
        let running = Arc::new(AtomicU64::new(0));
        let sent = Arc::new(AtomicU64::new(0));
        let entered = lua.create_function({
            let running = running.clone();
            move |_, ()| {
                running.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        })?;
        let requested = lua.create_function({
            let (running, sent) = (running.clone(), sent.clone());
            move |_, ()| Ok(sent.load(Ordering::SeqCst) == running.load(Ordering::SeqCst))
        })?;
        let spin: mlua::Function = lua
            .load(
                r#"
            local entered, requested = ...
            return function()
                entered()
                local seen = 0
                while seen < 2 do
                    for _ = 1, 2000 do end
                    if requested() then seen += 1 end
                end
            end
        "#,
            )
            .call((entered, requested))?;
        let done = Arc::new(AtomicBool::new(false));
        let requester = thread::spawn({
            let (handle, running, sent, done) =
                (handle.clone(), running.clone(), sent.clone(), done.clone());
            move || {
                let mut random = 0x9E37_79B9_7F4A_7C15_u64;
                let mut trial = 0;
                while !done.load(Ordering::Relaxed) {
                    if running.load(Ordering::SeqCst) == trial {
                        hint::spin_loop();
                        continue;
                    }
                    trial = running.load(Ordering::SeqCst);
                    random ^= random << 13;
                    random ^= random >> 7;
                    random ^= random << 17;
                    // The callback reads the request some tens of nanoseconds
                    // after a wake. Spread the request over that interval.
                    wake_vms(ptr::null());
                    for step in 0..(random >> 16) % 2048 {
                        hint::black_box(step);
                    }
                    assert!(handle.request());
                    sent.store(trial, Ordering::SeqCst);
                }
            }
        });
        let mut lost = Vec::new();
        for trial in 0..TRIALS {
            let completed = Cell::new(false);
            let result = handle.run(|| {
                spin.call::<()>(())?;
                completed.set(true);
                Ok(())
            });
            assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
            if completed.get() {
                lost.push(trial);
            }
        }
        done.store(true, Ordering::Relaxed);
        requester.join().unwrap();
        assert!(lost.is_empty(), "requests lost in trials {lost:?}");
        Ok(())
    }
}
