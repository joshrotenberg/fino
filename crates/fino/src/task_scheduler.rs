//! The scheduler core behind `@fino/task`.
//!
//! `@fino/task` opens a scope here and runs it. The scope's functions, its
//! queues and its driver are plain Luau C functions over one Rust record per
//! task, and the driver resumes task coroutines with `lua_resume` itself. A
//! task switch therefore runs no Luau but the task's own, and a task costs
//! its coroutine and one record, and its handle if the caller keeps it.
//!
//! The driver returns to `@fino/task` when only the host can make progress.
//! That module makes the host's blocking calls, so they may yield, and then
//! enters the driver again.
//!
//! Tasks due now run in arrival order, and timers by deadline and then
//! arrival. `tests/task_differential.rs` compares the order of every step with
//! an implementation in Luau.
//!
//! # Safety
//!
//! Luau raises errors by unwinding or by a long jump, depending on how it was
//! built. No function here catches one, and none keeps a value with a
//! destructor, or a reference into a scope, across a call that can raise or
//! run Luau code. A scope is reached through a raw pointer because its
//! functions re-enter one another: a task that the driver resumes spawns,
//! waits and cancels in the same scope.
//!
//! A task's coroutine is kept alive by the scope's `threads` table for as
//! long as its record names it. The record forgets the coroutine in the same
//! step that the table does. A task that a scheduler is running is idle, and
//! nothing forgets an idle task but the function that resumed it. The scope
//! can close while one of its tasks runs. `finish` then leaves that coroutine
//! in the table, which the function that resumed it keeps alive.
//!
//! The host's clock and event functions run in the middle of a step and may
//! call back into the scope, so a step looks again at whatever it knew before
//! such a call. A closed scope has no task records, so a step also asks
//! whether the scope is still open before it uses a slot.
//!
//! # Yielding
//!
//! Luau lets a function called by a C function yield only if the C function
//! has a continuation. The call then returns to Rust with the coroutine
//! suspended, and Rust must return at once. `cancel` alone has one, so that
//! `disarm`, `pass` and a cleanup may wait, and it makes every call to
//! foreign code as the last thing it does. Every other function here has
//! none, and Luau raises an error where something it calls tries to yield.
//!
//! # Reach
//!
//! Only `@fino/task` and its channel can require this module, but a script can find that
//! module's `require` through `getfenv`. So nothing here trusts its caller
//! for more than the types it checks.

use std::{
    cell::Cell,
    collections::HashMap,
    ffi::{CStr, c_int, c_void},
    hash::{BuildHasherDefault, Hasher},
    ptr,
};

use mlua::{
    Function, Lua, Table,
    ffi::{self, lua_State},
};

use crate::task_clock::{self, Reading};

// Where a task waits.
/// Running, finished its turn without waiting, or suspended by a cancelled scope.
const IDLE: u8 = 0;
/// Due now, in arrival order.
const READY: u8 = 1;
/// In the deadline heap.
const TIMER: u8 = 2;
/// Waiting for a host event.
const PARKED: u8 = 3;
/// The slot holds no task.
const FREE: u8 = 4;
/// Waiting for a channel without a limit.
const LISTENING: u8 = 6;
/// Cancelled while ready. The slot is reused once the driver passes its
/// place in the queue, so a queue entry never names a newer task.
const DROPPED: u8 = 5;

/// What the scope's driver waits for when it returns to `@fino/task`.
#[derive(Clone, Copy)]
enum Pending {
    /// Nothing: the first call starts the scope.
    Start,
    /// Host events, or a deadline that is looked at again afterwards.
    Events,
    /// One look at the host's events while the job, which is due, holds its turn.
    Turn(Job),
    /// The deadline of the job, on a clock without events.
    Deadline(Job),
    /// Never entered again: the driver runs, failed or is done.
    Closed,
}

/// The queued task the driver chose to resume next.
#[derive(Clone, Copy)]
struct Job {
    slot: u32,
    /// The queue the task was in and its arrival number. If either changed,
    /// the task was cancelled in the meantime.
    state: u8,
    order: u64,
    /// The clock's reading when the job was chosen.
    now: f64,
}

const HAS_EVENT: u8 = 1;
const HAS_ABANDON: u8 = 2;
const IN_CHANNEL: u8 = 4;

// What a task's last yield was.
const FOREIGN: u8 = 0;
const WAIT: u8 = 1;
const EVENT: u8 = 2;
const LISTEN: u8 = 3;

/// A clock without host events re-polls a waiting provider at this interval.
const EVENT_POLL: f64 = 0.005;
/// A scope that always has runnable tasks still lets the host deliver events.
const EVENT_TURN: u32 = 64;

const CLOCK_RANGE: &CStr = c"task clock must return finite, non-decreasing seconds";
const DEADLINE_RANGE: &CStr = c"task deadline exceeds the clock range";
const DURATION_RANGE: &CStr = c"task duration must be finite and non-negative";
const SCOPE_CLOSED: &CStr = c"task scope is closed";
const STUCK: &CStr = c"a task waits for a channel and nothing is left that can send to it; close the channel after the last value";

// The upvalues of every function of a scope.
const STATE: c_int = ffi::lua_upvalueindex(1);
const THREADS: c_int = ffi::lua_upvalueindex(2);
const REFS: c_int = ffi::lua_upvalueindex(3);
/// The string `cancel`, which Luau would otherwise intern for every handle.
const CANCEL_KEY: c_int = ffi::lua_upvalueindex(4);

// A scope's Luau values, by their place in its `refs` table. That table is
// also the metatable of the scope's userdata, which is how a handle reaches
// it from the userdata alone.
/// The host's clock.
const CLOCK: c_int = 1;
/// The host's `events`, or nil.
const HOST: c_int = 2;
const OWNER: c_int = 3;
/// The array the host stores fired event slots in.
const FIRED: c_int = 4;
/// The host event each task waits for or was woken by, or the list of the
/// channel it waits for, by task slot.
const EVENTS: c_int = 5;
/// The cleanup of each task that waits for a host event or a channel, by
/// task slot.
const ABANDONS: c_int = 6;
const RAISE: c_int = 7;
const CHECK_DURATION: c_int = 8;
const TRACEBACK: c_int = 9;
const THREADS_REF: c_int = 10;
/// The standard clock's `now`, which owns what `Scope::reading` points to.
const STANDARD_NOW: c_int = 11;
/// The VM's shared record, which `Scope::shared` points to.
const SHARED_REF: c_int = 12;
const REFS_LEN: c_int = 12;

/// A handle names its task by slot and generation in one number, which
/// stays exact below 2^53. A slot that has used every generation retires.
const GENERATION_BITS: u32 = 21;
const GENERATION_LIMIT: u32 = (1 << GENERATION_BITS) - 1;
/// Slots index a Luau array, whose indices are C integers.
const SLOT_LIMIT: usize = c_int::MAX as usize - 1;
const NO_JOB: u32 = u32::MAX;

unsafe extern "C-unwind" {
    /// Whether the caller of the running C function uses any result of the
    /// call. Defined in `native/frame.cpp`.
    fn fino_result_is_used(state: *mut lua_State) -> bool;
}

struct Task {
    /// Null when the slot holds no task.
    thread: *mut lua_State,
    deadline: f64,
    /// The arrival number of a queued task, or the event slot of a parked one.
    order: u64,
    /// When the task began its timed wait. NaN for a task that has not run
    /// or was woken by an event, which resumes with no elapsed time.
    started: f64,
    generation: u32,
    state: u8,
    flags: u8,
}

#[derive(Clone, Copy)]
struct Timer {
    deadline: f64,
    order: u64,
    slot: u32,
}

impl Timer {
    fn before(&self, deadline: f64, order: u64) -> bool {
        self.deadline < deadline || (self.deadline == deadline && self.order < order)
    }
}

/// Event slots are small consecutive integers.
#[derive(Default)]
struct SlotHasher(u64);

impl Hasher for SlotHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// What every scope of one VM shares: the task that a scheduler is resuming
/// at this moment and the scope that owns it. A resume inside a resume puts
/// the outer pair back when it returns, so the pair always describes the
/// innermost task that is running.
struct Shared {
    task: Cell<*mut lua_State>,
    /// The scope's userdata, used only as a key of the `scopes` table.
    scope: Cell<*mut c_void>,
}

thread_local! {
    /// The task that runs on this thread, and how many tasks below it on the
    /// stack are inside a `spawn` that has not returned.
    static RUNNING: Cell<(*mut lua_State, u32)> = const { Cell::new((std::ptr::null_mut(), 0)) };
}

/// Whether the code that runs in `state` could wait at this point without
/// another task being in the middle of its work. That is so for a task that a
/// scheduler resumed, and not for one that is still inside the `spawn` that
/// started it.
#[cfg(feature = "host")]
pub(crate) fn nothing_is_interrupted(state: *mut lua_State) -> bool {
    RUNNING.get() == (state, 0)
}

struct Scope {
    shared: *const Shared,
    /// The standard clock's reading, or null for a clock that is called.
    reading: *const Reading,
    has_events: bool,
    cancelled: bool,
    closed: bool,
    /// True while `last_time` is a reading the driver took after the last
    /// task stopped running, so the next job can use it. A reading taken
    /// while a task was still running is stale by however long it ran on.
    fresh: bool,
    yielded: u8,
    yielder: *mut lua_State,
    duration: f64,
    /// The task this scope is resuming, which is the usual caller of its
    /// functions.
    active: *mut lua_State,
    order: u64,
    last_time: f64,
    event_slots: u64,
    pending: Pending,
    /// Tasks run since the host last looked at its events.
    turns: u32,
    tasks: Vec<Task>,
    /// What a closed scope remembers of its tasks: the slot and generation
    /// of each that waited and had a cleanup. See `run_cleanup`.
    cleanups: Vec<(u32, u32)>,
    /// Each timer's place in `heap`, by task slot.
    position: Vec<u32>,
    free: Vec<u32>,
    // Tasks due now run in arrival order. Arrivals during a pass over
    // `current` collect in `incoming`.
    current: Vec<u32>,
    cursor: usize,
    incoming: Vec<u32>,
    /// Timed waits, as a binary heap ordered by deadline and then arrival.
    heap: Vec<Timer>,
    parked: HashMap<u64, u32, BuildHasherDefault<SlotHasher>>,
    /// How many tasks wait for a channel without a limit.
    listening: usize,
}

impl Scope {
    fn new(shared: *const Shared, reading: *const Reading, has_events: bool) -> Self {
        Self {
            shared,
            reading,
            has_events,
            cancelled: false,
            closed: false,
            fresh: false,
            yielded: FOREIGN,
            yielder: ptr::null_mut(),
            duration: 0.0,
            active: ptr::null_mut(),
            order: 0,
            last_time: 0.0,
            event_slots: 0,
            pending: Pending::Start,
            turns: 0,
            tasks: Vec::new(),
            cleanups: Vec::new(),
            position: Vec::new(),
            free: Vec::new(),
            current: Vec::new(),
            cursor: 0,
            incoming: Vec::new(),
            heap: Vec::new(),
            parked: HashMap::default(),
            listening: 0,
        }
    }

    /// A slot for a new task, or `None` when the scope has as many as a
    /// Luau array can index.
    fn allocate(&mut self) -> Option<u32> {
        if let Some(slot) = self.free.pop() {
            return Some(slot);
        }
        if self.tasks.len() >= SLOT_LIMIT {
            return None;
        }
        self.tasks.push(Task {
            thread: ptr::null_mut(),
            deadline: 0.0,
            order: 0,
            started: f64::NAN,
            generation: 0,
            state: FREE,
            flags: 0,
        });
        self.position.push(0);
        Some((self.tasks.len() - 1) as u32)
    }

    /// Let a later task use the slot, unless its handles could then be
    /// mistaken for an earlier task's.
    fn recycle(&mut self, slot: u32) {
        let task = &mut self.tasks[slot as usize];
        task.state = FREE;
        if task.generation < GENERATION_LIMIT {
            self.free.push(slot);
        }
    }

    fn owns(&self, thread: *mut lua_State, data: *mut c_void) -> bool {
        (data as usize)
            .checked_sub(1)
            .and_then(|slot| self.tasks.get(slot))
            .is_some_and(|task| task.thread == thread)
    }

    fn sift_up(&mut self, timer: Timer, mut index: usize) {
        while index > 0 {
            let above = (index - 1) / 2;
            let parent = self.heap[above];
            if !timer.before(parent.deadline, parent.order) {
                break;
            }
            self.heap[index] = parent;
            self.position[parent.slot as usize] = index as u32;
            index = above;
        }
        self.heap[index] = timer;
        self.position[timer.slot as usize] = index as u32;
    }

    fn sift_down(&mut self, timer: Timer, mut index: usize) {
        let count = self.heap.len();
        loop {
            let mut below = index * 2 + 1;
            if below >= count {
                break;
            }
            let mut child = self.heap[below];
            if below + 1 < count {
                let right = self.heap[below + 1];
                if right.before(child.deadline, child.order) {
                    below += 1;
                    child = right;
                }
            }
            if !child.before(timer.deadline, timer.order) {
                break;
            }
            self.heap[index] = child;
            self.position[child.slot as usize] = index as u32;
            index = below;
        }
        self.heap[index] = timer;
        self.position[timer.slot as usize] = index as u32;
    }

    fn push_timer(&mut self, timer: Timer) {
        let index = self.heap.len();
        self.heap.push(timer);
        self.sift_up(timer, index);
    }

    fn remove_timer(&mut self, slot: u32) {
        let index = self.position[slot as usize] as usize;
        let removed = self.heap[index];
        let Some(last) = self.heap.pop() else {
            return;
        };
        if index < self.heap.len() {
            if last.before(removed.deadline, removed.order) {
                self.sift_up(last, index);
            } else {
                self.sift_down(last, index);
            }
        }
    }

    /// The earliest queued task, by deadline and then arrival. It stays in
    /// its queue.
    fn choose(&mut self) -> Option<Job> {
        let mut job = NO_JOB;
        loop {
            if self.cursor >= self.current.len() {
                if self.incoming.is_empty() {
                    break;
                }
                self.current.clear();
                std::mem::swap(&mut self.current, &mut self.incoming);
                self.cursor = 0;
            }
            let candidate = self.current[self.cursor];
            match self.tasks[candidate as usize].state {
                READY => {
                    job = candidate;
                    break;
                }
                // Cancelled while it was queued.
                DROPPED => self.recycle(candidate),
                // A cancel that failed in the host left the task here.
                _ => {}
            }
            self.cursor += 1;
        }
        if let Some(timer) = self.heap.first() {
            let ready = self.tasks.get(job as usize);
            if ready.is_none_or(|ready| timer.before(ready.deadline, ready.order)) {
                job = timer.slot;
            }
        }
        let task = self.tasks.get(job as usize)?;
        Some(Job {
            slot: job,
            state: task.state,
            order: task.order,
            now: f64::NAN,
        })
    }

    /// Whether the job is where `choose` found it. The host can cancel the
    /// task or close the scope whenever the scheduler calls it.
    fn still_queued(&self, job: Job) -> bool {
        self.tasks
            .get(job.slot as usize)
            .is_some_and(|task| task.state == job.state && task.order == job.order)
    }

    /// Queue a task for `now + seconds`. The clock never runs backwards, so
    /// tasks due at the current reading already arrive in (deadline, order)
    /// sequence and skip the heap. Returns false when the deadline is out of
    /// range, and changes nothing. A closed scope runs nothing more, so there
    /// is nothing to queue.
    fn schedule(&mut self, slot: u32, now: f64, seconds: f64, started: f64) -> bool {
        self.schedule_at(slot, now, now + seconds, started)
    }

    /// Queue a task for a deadline that is not before `now`.
    fn schedule_at(&mut self, slot: u32, now: f64, deadline: f64, started: f64) -> bool {
        if deadline.is_nan() || deadline >= f64::INFINITY {
            return false;
        }
        if self.closed {
            return true;
        }
        self.order += 1;
        let order = self.order;
        let task = &mut self.tasks[slot as usize];
        task.deadline = deadline;
        task.order = order;
        task.started = started;
        if deadline == now {
            task.state = READY;
            self.incoming.push(slot);
        } else {
            task.state = TIMER;
            self.push_timer(Timer {
                deadline,
                order,
                slot,
            });
        }
        true
    }

    /// The state of the task in `slot` if it still is in the wait, or in the
    /// queue, that has this arrival number. No two of a scope share one.
    fn waits(&self, slot: f64, order: f64) -> Option<u8> {
        if self.cancelled || self.closed {
            return None;
        }
        let task = self.tasks.get(slot as usize)?;
        let queued = matches!(task.state, READY | TIMER | LISTENING);
        (queued && task.order as f64 == order).then_some(task.state)
    }

    /// End a wait for a channel. The task gets a new arrival number, which
    /// this returns. `None` if the wait is over already.
    fn rouse(&mut self, slot: f64, order: f64) -> Option<u64> {
        let state = self.waits(slot, order)?;
        let slot = slot as u32;
        match state {
            TIMER => self.remove_timer(slot),
            LISTENING => self.listening -= 1,
            _ => return None,
        }
        let started = self.tasks[slot as usize].started;
        // The latest reading is in range.
        self.schedule(slot, self.last_time, 0.0, started);
        Some(self.order)
    }
}

/// The record in `slot`.
///
/// # Safety
///
/// `scope` must be live and open, and `slot` one of its slots. The reference
/// must be dropped before anything runs Luau or adds a task.
unsafe fn record<'a>(scope: *mut Scope, slot: u32) -> &'a mut Task {
    // SAFETY: the caller keeps the reference to itself for its short life.
    unsafe { &mut (&mut (*scope).tasks)[slot as usize] }
}

/// The state one scope function works on: the scope and where its two
/// tables are on the stack, as absolute or upvalue indices.
#[derive(Clone, Copy)]
struct Cx {
    state: *mut lua_State,
    scope: *mut Scope,
    threads: c_int,
    refs: c_int,
}

/// The scope behind the running function.
///
/// # Safety
///
/// `state` must be executing a closure that `open` made for a scope.
unsafe fn cx(state: *mut lua_State) -> Cx {
    // SAFETY: `open` stored the scope's userdata as the first upvalue, and
    // the closure keeps it alive for the call.
    let scope = unsafe { ffi::lua_touserdata(state, STATE).cast::<Scope>() };
    Cx {
        state,
        scope,
        threads: THREADS,
        refs: REFS,
    }
}

/// Raise the string on top of the stack through `@fino/task`'s `raise`,
/// which names that module as the place of the error.
unsafe fn raise_top(cx: Cx) -> ! {
    // SAFETY: the caller's stack has room for the function, and `lua_error`
    // takes the string should `raise` return.
    unsafe {
        ffi::lua_rawgeti_(cx.state, cx.refs, RAISE);
        ffi::lua_pushvalue(cx.state, -2);
        ffi::lua_call(cx.state, 1, 0);
        ffi::lua_error(cx.state)
    }
}

unsafe fn raise(cx: Cx, message: &CStr) -> ! {
    // SAFETY: Luau copies the message.
    unsafe {
        ffi::lua_pushstring_(cx.state, message.as_ptr());
        raise_top(cx)
    }
}

/// Raise `message` as it is, with no position.
unsafe fn raise_plain(state: *mut lua_State, message: &CStr) -> ! {
    // SAFETY: Luau copies the message.
    unsafe {
        ffi::lua_pushstring_(state, message.as_ptr());
        ffi::lua_error(state)
    }
}

/// Run the duration check of `@fino/task` on the value at `index`. It raises
/// what Luau says about a value that is not a duration.
unsafe fn refuse_duration(cx: Cx, index: c_int) -> ! {
    // SAFETY: the stack has room for the function and its argument.
    unsafe {
        ffi::lua_rawgeti_(cx.state, cx.refs, CHECK_DURATION);
        ffi::lua_pushvalue(cx.state, index);
        ffi::lua_call(cx.state, 1, 0);
        raise(cx, DURATION_RANGE)
    }
}

/// A duration is a finite, non-negative number.
fn in_range(seconds: f64) -> bool {
    (0.0..f64::INFINITY).contains(&seconds)
}

/// Read the scope's clock, which must not run backwards.
///
/// A clock that is not the standard one may run any code here, so the caller
/// must not rely on what it knew of the scope before.
unsafe fn read_clock(cx: Cx) -> f64 {
    // SAFETY: `reading` is null or belongs to the function that the scope's
    // `refs` table holds.
    unsafe {
        let scope = cx.scope;
        let now = match (*scope).reading.as_ref().and_then(Reading::quiet) {
            Some(now) => now,
            None => call_clock(cx),
        };
        if !((*scope).last_time..f64::INFINITY).contains(&now) {
            raise(cx, CLOCK_RANGE);
        }
        (*scope).last_time = now;
        now
    }
}

/// Call the clock's `now`.
#[cold]
unsafe fn call_clock(cx: Cx) -> f64 {
    // SAFETY: the stack has room for the clock and the call's one result.
    unsafe {
        let state = cx.state;
        if (*cx.scope).reading.is_null() {
            ffi::lua_rawgeti_(state, cx.refs, CLOCK);
            ffi::lua_getfield(state, -1, c"now".as_ptr());
            ffi::lua_remove(state, -2);
            if ffi::lua_type(state, -1) == ffi::LUA_TNIL {
                raise(cx, c"attempt to call a nil value");
            }
        } else {
            ffi::lua_rawgeti_(state, cx.refs, STANDARD_NOW);
        }
        ffi::lua_call(state, 0, 1);
        if ffi::lua_type(state, -1) != ffi::LUA_TNUMBER {
            raise(cx, CLOCK_RANGE);
        }
        let now = ffi::lua_tonumber(state, -1);
        ffi::lua_pop(state, 1);
        now
    }
}

/// Push the host's event function `name`, ready for its arguments.
unsafe fn push_host(cx: Cx, name: &CStr) {
    // SAFETY: the stack has room for the table and the function.
    unsafe {
        ffi::lua_rawgeti_(cx.state, cx.refs, HOST);
        ffi::lua_getfield(cx.state, -1, name.as_ptr());
        ffi::lua_remove(cx.state, -2);
    }
}

unsafe fn schedule(cx: Cx, slot: u32, now: f64, seconds: f64, started: f64) {
    // SAFETY: no reference into the scope outlives the call.
    unsafe {
        if !(*cx.scope).schedule(slot, now, seconds, started) {
            raise(cx, DEADLINE_RANGE);
        }
    }
}

/// Store `false` in a slot of one of the scope's per-task tables. The
/// collector retires the key of a nil field, and the next write would then
/// have to rebuild the table.
unsafe fn clear_ref(cx: Cx, table: c_int, slot: u32) {
    // SAFETY: the slot was written before, so the store allocates nothing.
    unsafe {
        ffi::lua_rawgeti_(cx.state, cx.refs, table);
        ffi::lua_pushboolean(cx.state, 0);
        ffi::lua_rawseti_(cx.state, -2, slot as c_int + 1);
        ffi::lua_pop(cx.state, 1);
    }
}

/// Push what `clear_ref` clears.
unsafe fn push_ref(cx: Cx, table: c_int, slot: u32) {
    // SAFETY: the stack has room for the table and the value.
    unsafe {
        ffi::lua_rawgeti_(cx.state, cx.refs, table);
        ffi::lua_rawgeti_(cx.state, -1, slot as c_int + 1);
        ffi::lua_remove(cx.state, -2);
    }
}

/// Forget the event and the cleanup of a task that leaves its wait.
unsafe fn clear_event(cx: Cx, slot: u32) {
    // SAFETY: as for `clear_ref`.
    unsafe {
        let task = record(cx.scope, slot);
        let flags = std::mem::take(&mut task.flags);
        if flags & (HAS_EVENT | IN_CHANNEL) != 0 {
            clear_ref(cx, EVENTS, slot);
        }
        if flags & HAS_ABANDON != 0 {
            clear_ref(cx, ABANDONS, slot);
        }
    }
}

/// End a task: its record forgets the coroutine, its handles go stale and
/// the scope stops keeping the coroutine alive. The caller is done with the
/// coroutine, or holds it on a stack.
unsafe fn forget(cx: Cx, slot: u32) {
    // SAFETY: the coroutine is alive until the store below, which replaces
    // an existing array element and so cannot raise or collect. The caller
    // knows that the scope is open, so the record names a coroutine.
    unsafe {
        clear_event(cx, slot);
        let task = record(cx.scope, slot);
        ffi::lua_setthreaddata(task.thread, ptr::null_mut());
        task.thread = ptr::null_mut();
        task.generation += 1;
        task.state = IDLE;
        ffi::lua_pushboolean(cx.state, 0);
        ffi::lua_rawseti_(cx.state, cx.threads, slot as c_int + 1);
    }
}

/// End a task and free its slot, unless its scope closed and did so already.
unsafe fn retire(cx: Cx, slot: u32) {
    // SAFETY: as for `forget`.
    unsafe {
        if (*cx.scope).closed {
            return;
        }
        forget(cx, slot);
        (*cx.scope).recycle(slot);
    }
}

/// Make a task that will run the function at `callback`, and leave the
/// stack as it was.
unsafe fn make_task(cx: Cx, callback: c_int) -> u32 {
    // SAFETY: the stack has room for five values. The record names the new
    // coroutine only once the scope's table holds it.
    unsafe {
        let Cx { state, scope, .. } = cx;
        if (*scope).cancelled || (*scope).closed {
            raise(cx, SCOPE_CLOSED);
        }
        let kind = ffi::lua_type(state, callback);
        if kind != ffi::LUA_TFUNCTION {
            // What `coroutine.create` says about the value, or about nil when
            // there is none.
            let name = ffi::lua_typename(state, kind.max(ffi::LUA_TNIL));
            ffi::lua_pushliteral(
                state,
                c"invalid argument #1 to 'create' (function expected, got ",
            );
            ffi::lua_pushstring_(state, name);
            ffi::lua_pushliteral(state, c")");
            ffi::lua_concat(state, 3);
            raise_top(cx);
        }
        let worker = ffi::lua_newthread(state);
        ffi::lua_xpush(state, worker, callback);
        let Some(slot) = (*scope).allocate() else {
            raise(cx, c"task scope has too many tasks");
        };
        ffi::lua_rawseti_(state, cx.threads, slot as c_int + 1);
        let task = record(scope, slot);
        task.thread = worker;
        task.state = IDLE;
        task.flags = 0;
        task.started = f64::NAN;
        ffi::lua_setthreaddata(worker, (slot as usize + 1) as *mut c_void);
        slot
    }
}

/// Push the handle of the task in `slot`: a frozen table whose `cancel`
/// closes the task.
unsafe fn push_handle(cx: Cx, slot: u32) {
    // SAFETY: called from a scope function, whose upvalues these are, with
    // room for four values.
    unsafe {
        let state = cx.state;
        let generation = record(cx.scope, slot).generation;
        let id = (u64::from(slot) << GENERATION_BITS) | u64::from(generation);
        ffi::lua_createtable(state, 0, 1);
        ffi::lua_pushvalue(state, CANCEL_KEY);
        ffi::lua_pushvalue(state, STATE);
        ffi::lua_pushnumber(state, id as f64);
        ffi::lua_pushcclosurek(state, cancel, c"cancel".as_ptr(), 2, Some(cancelled));
        ffi::lua_rawset(state, -3);
        ffi::lua_setreadonly(state, -1, 1);
    }
}

/// Raise the error on top of the stack, which a task failed with. Its
/// coroutine is below it. The driver adds the task's traceback to a message,
/// and leaves any other value as it is so that a host error, the typed
/// interrupt included, survives.
unsafe fn fail(cx: Cx, driver: bool) -> ! {
    // SAFETY: the stack has room for the traceback call.
    unsafe {
        let state = cx.state;
        if driver && ffi::lua_type(state, -1) == ffi::LUA_TSTRING {
            ffi::lua_rawgeti_(state, cx.refs, TRACEBACK);
            ffi::lua_insert(state, -3);
            ffi::lua_call(state, 2, 1);
        }
        ffi::lua_error(state)
    }
}

/// Run a task until it waits, finishes or fails, and queue it again if it
/// waited. `elapsed` is what its wait reports, or NaN for nothing.
unsafe fn resume(cx: Cx, slot: u32, elapsed: f64, driver: bool) {
    // SAFETY: the scope's table holds the task's coroutine until `retire`,
    // whatever else happens to the scope while it runs. A coroutine that
    // yielded or has not started has room for one argument. Nothing borrowed
    // from the scope is held across `lua_resume`, during which the task
    // re-enters the scope's functions.
    unsafe {
        let Cx { state, scope, .. } = cx;
        let task = record(scope, slot);
        let worker = task.thread;
        task.state = IDLE;
        if task.flags != 0 {
            clear_event(cx, slot);
        }

        // A task that `spawn` just made can start, and one that yielded can
        // go on. Any other one needs a look.
        if driver && ffi::lua_status(worker) != ffi::LUA_YIELD {
            let status = ffi::lua_costatus(state, worker);
            if status != ffi::LUA_COSUS {
                // Something other than this scheduler ran the coroutine.
                // Report what `coroutine.resume` would.
                ffi::lua_rawgeti_(state, cx.threads, slot as c_int + 1);
                retire(cx, slot);
                let message = match status {
                    ffi::LUA_CORUN => c"cannot resume running coroutine",
                    ffi::LUA_CONOR => c"cannot resume normal coroutine",
                    _ => c"cannot resume dead coroutine",
                };
                ffi::lua_pushstring_(state, message.as_ptr());
                fail(cx, driver);
            }
        }

        // Every pointer saved here is that of a task or scope further down
        // the chain of resumes, which therefore outlives this one.
        let shared = (*scope).shared;
        let outer = ((*scope).active, (*shared).task.get(), (*shared).scope.get());
        (*scope).active = worker;
        (*shared).task.set(worker);
        (*shared).scope.set(scope.cast());
        let below = RUNNING.get();
        RUNNING.set((worker, below.1 + u32::from(!driver)));
        (*scope).yielded = FOREIGN;
        if elapsed.is_nan() {
            ffi::lua_pushnil(worker);
        } else {
            ffi::lua_pushnumber(worker, elapsed);
        }
        let mut status = ffi::lua_resume_(worker, state, 1);
        while status == ffi::LUA_BREAK {
            // A debugger stopped the task. Nothing here can hand the stop
            // to the scope's caller, so the task runs on.
            status = ffi::lua_resume_(worker, state, 0);
        }
        (*scope).active = outer.0;
        (*shared).task.set(outer.1);
        (*shared).scope.set(outer.2);
        RUNNING.set(below);

        if status == ffi::LUA_YIELD {
            // Only `wait` and `listen` record a yield, so the task is
            // suspended in one of them.
            let yielded = if (*scope).yielder == worker {
                (*scope).yielded
            } else {
                FOREIGN
            };
            let duration = (*scope).duration;
            (*scope).yielded = FOREIGN;
            if yielded == WAIT {
                if !(*scope).cancelled && !(*scope).closed {
                    let now = read_clock(cx);
                    // Nothing runs between this reading and the driver's next job.
                    (*scope).fresh = driver;
                    schedule(cx, slot, now, duration, now);
                }
            } else if (*scope).cancelled {
                ffi::lua_settop(worker, 0);
            } else if yielded == EVENT {
                // A provider waits for its host event instead of a duration.
                if !(*scope).closed {
                    ffi::lua_xmove(worker, state, 2);
                    park(cx, slot);
                    (*scope).fresh = false;
                }
            } else if yielded == LISTEN {
                if !(*scope).closed {
                    ffi::lua_xmove(worker, state, 2);
                    enlist(cx, slot, duration);
                    (*scope).fresh = false;
                }
            } else {
                ffi::lua_resetthread(worker);
                retire(cx, slot);
                raise_plain(state, c"scheduled tasks must yield through scope.wait");
            }
        } else if status == ffi::LUA_OK {
            // Results left on its stack would make the coroutine look new.
            ffi::lua_settop(worker, 0);
            retire(cx, slot);
        } else {
            // Keep the coroutine for its traceback after the scope lets go.
            ffi::lua_rawgeti_(state, cx.threads, slot as c_int + 1);
            ffi::lua_xmove(worker, state, 1);
            retire(cx, slot);
            fail(cx, driver);
        }
    }
}

/// Make the task in `slot` wait for the host event below the top of the
/// stack. The top is its cleanup or nil. Pops both.
unsafe fn park(cx: Cx, slot: u32) {
    // SAFETY: the stack holds the two values and has room for the call to
    // the host. The record is looked up again after each call, since the
    // host may add tasks. This one is idle, so the host cannot cancel it,
    // but the host can close the scope.
    unsafe {
        let Cx { state, scope, .. } = cx;
        let event = ffi::lua_gettop(state) - 1;
        let abandon = ffi::lua_type(state, event + 1);
        if abandon != ffi::LUA_TNIL && abandon != ffi::LUA_TFUNCTION {
            raise(cx, c"task event cleanup must be a function");
        }
        if (*scope).has_events {
            (*scope).event_slots += 1;
            let number = (*scope).event_slots;
            push_host(cx, c"arm");
            ffi::lua_rawgeti_(state, cx.refs, OWNER);
            ffi::lua_pushvalue(state, event);
            ffi::lua_pushnumber(state, number as f64);
            ffi::lua_call(state, 3, 1);
            let fired = ffi::lua_toboolean(state, -1) != 0;
            ffi::lua_pop(state, 1);
            if (*scope).closed {
                ffi::lua_settop(state, event - 1);
                return;
            }
            if fired {
                let now = read_clock(cx);
                schedule(cx, slot, now, 0.0, f64::NAN);
                if (*scope).closed {
                    ffi::lua_settop(state, event - 1);
                    return;
                }
            } else {
                let task = record(scope, slot);
                task.state = PARKED;
                task.order = number;
                (*scope).parked.insert(number, slot);
            }
            ffi::lua_rawgeti_(state, cx.refs, EVENTS);
            ffi::lua_pushvalue(state, event);
            ffi::lua_rawseti_(state, -2, slot as c_int + 1);
            ffi::lua_pop(state, 1);
            record(scope, slot).flags |= HAS_EVENT;
        } else {
            let now = read_clock(cx);
            schedule(cx, slot, now, EVENT_POLL, f64::NAN);
            if (*scope).closed {
                ffi::lua_settop(state, event - 1);
                return;
            }
        }
        if abandon == ffi::LUA_TFUNCTION {
            ffi::lua_rawgeti_(state, cx.refs, ABANDONS);
            ffi::lua_pushvalue(state, event + 1);
            ffi::lua_rawseti_(state, -2, slot as c_int + 1);
            ffi::lua_pop(state, 1);
            record(scope, slot).flags |= HAS_ABANDON;
        }
        ffi::lua_settop(state, event - 1);
    }
}

/// Make the task in `slot` wait for a channel, for `seconds` or, when that is
/// NaN, without a limit. The top of the stack is its cleanup. The table below
/// it learns the slot and the arrival number, by which `rouse` finds the wait,
/// and has the channel's list of waiters in `list`. It also learns the
/// deadline, which holds if the same table waits again. Pops both.
unsafe fn enlist(cx: Cx, slot: u32, seconds: f64) {
    // SAFETY: `listen` checked the two values and passed the fields' names, so
    // the stores add no key. The task is idle, so the clock cannot cancel it,
    // but the clock can close the scope.
    unsafe {
        let Cx { state, scope, .. } = cx;
        let waiter = ffi::lua_gettop(state) - 1;
        if seconds.is_nan() {
            (*scope).order += 1;
            (*scope).listening += 1;
            let order = (*scope).order;
            let task = record(scope, slot);
            task.state = LISTENING;
            task.order = order;
            task.started = f64::NAN;
        } else {
            let now = read_clock(cx);
            let set = ffi::lua_rawgetfield(state, waiter, c"deadline".as_ptr());
            let deadline = if set == ffi::LUA_TNUMBER {
                now.max(ffi::lua_tonumber(state, -1))
            } else {
                now + seconds
            };
            ffi::lua_pop(state, 1);
            if !(*scope).schedule_at(slot, now, deadline, now) {
                raise(cx, DEADLINE_RANGE);
            }
            if (*scope).closed {
                ffi::lua_settop(state, waiter - 1);
                return;
            }
            ffi::lua_pushnumber(state, deadline);
            ffi::lua_rawsetfield(state, waiter, c"deadline".as_ptr());
        }
        ffi::lua_rawgeti_(state, cx.refs, ABANDONS);
        ffi::lua_pushvalue(state, waiter + 1);
        ffi::lua_rawseti_(state, -2, slot as c_int + 1);
        ffi::lua_rawgeti_(state, cx.refs, EVENTS);
        ffi::lua_rawgetfield(state, waiter, c"list".as_ptr());
        ffi::lua_rawseti_(state, -2, slot as c_int + 1);
        ffi::lua_pop(state, 2);
        record(scope, slot).flags |= HAS_ABANDON | IN_CHANNEL;
        let order = record(scope, slot).order;
        ffi::lua_pushnumber(state, f64::from(slot));
        ffi::lua_rawsetfield(state, waiter, c"slot".as_ptr());
        ffi::lua_pushnumber(state, order as f64);
        ffi::lua_rawsetfield(state, waiter, c"order".as_ptr());
        ffi::lua_settop(state, waiter - 1);
    }
}

/// Queue the tasks whose event slots the host reported.
/// `count` is the stack index of how many there are.
unsafe fn wake(cx: Cx, count: c_int) {
    // SAFETY: the stack has room for the array and one element.
    unsafe {
        if ffi::lua_type(cx.state, count) != ffi::LUA_TNUMBER {
            raise(cx, c"task events must return how many slots fired");
        }
        let woken = ffi::lua_tonumber(cx.state, count);
        if woken == 0.0 {
            return;
        }
        let Cx { state, scope, .. } = cx;
        let now = read_clock(cx);
        (*scope).fresh = true;
        ffi::lua_rawgeti_(state, cx.refs, FIRED);
        let count = if woken >= 1.0 {
            woken.min(f64::from(c_int::MAX)) as c_int
        } else {
            0
        };
        for index in 1..=count {
            ffi::lua_rawgeti_(state, -1, index);
            let number = ffi::lua_tonumber(state, -1);
            let is_number = ffi::lua_type(state, -1) == ffi::LUA_TNUMBER;
            ffi::lua_pop(state, 1);
            if !is_number || number < 1.0 || number.fract() != 0.0 || number >= 1e18 {
                continue;
            }
            if let Some(slot) = (*scope).parked.remove(&(number as u64)) {
                schedule(cx, slot, now, 0.0, f64::NAN);
            }
        }
        ffi::lua_pop(state, 1);
    }
}

/// The scope and the task that a handle names, with the generation that
/// tells this task from later ones in its slot.
unsafe fn named_task(state: *mut lua_State) -> (*mut Scope, u32, u32) {
    // SAFETY: Luau calls `cancel` and `cancelled` as the closure that
    // `push_handle` made, whose first upvalue is the scope's userdata and
    // whose second names the task.
    unsafe {
        let scope = ffi::lua_touserdata(state, ffi::lua_upvalueindex(1)).cast::<Scope>();
        let id = ffi::lua_tonumber(state, ffi::lua_upvalueindex(2)) as u64;
        let slot = (id >> GENERATION_BITS) as u32;
        (scope, slot, (id & u64::from(GENERATION_LIMIT)) as u32)
    }
}

// The stack of a `cancel` that calls the host. While it runs a cleanup, the
// stack is empty.
const CANCEL_REFS: c_int = 1;
const CANCEL_THREADS: c_int = 2;
/// The state and the order the task had, by which `cancelled` can tell
/// whether it ran in the meantime.
const CANCEL_STATE: c_int = 3;
const CANCEL_ORDER: c_int = 4;

/// `handle.cancel() -> boolean`
unsafe extern "C-unwind" fn cancel(state: *mut lua_State) -> c_int {
    // SAFETY: as for `named_task`. The userdata's metatable is the scope's
    // `refs` table.
    unsafe {
        let (scope, slot, generation) = named_task(state);
        if (*scope).closed || record(scope, slot).generation != generation {
            ffi::lua_pushboolean(state, 0);
            return 1;
        }
        ffi::lua_settop(state, 0);
        ffi::lua_getmetatable(state, ffi::lua_upvalueindex(1));
        ffi::lua_rawgeti_(state, CANCEL_REFS, THREADS_REF);
        cancel_task(state, scope, slot)
    }
}

/// Cancel the task in `slot` if it is queued or waits. The caller returns
/// what this returns, as Luau may have suspended the coroutine.
unsafe fn cancel_task(state: *mut lua_State, scope: *mut Scope, slot: u32) -> c_int {
    // SAFETY: called by `cancel` or `cancelled` with their stack, on a scope
    // that is open and a slot that holds the task they name.
    unsafe {
        let task = record(scope, slot);
        let (waits, order) = (task.state, task.order);
        let woken = waits == READY && task.flags & HAS_EVENT != 0;
        if waits == PARKED {
            // The task no longer hears the event, whatever `disarm` does. It
            // stays cancellable until `disarm` has returned.
            (*scope).parked.remove(&order);
        } else if !matches!(waits, READY | TIMER | LISTENING) {
            ffi::lua_pushboolean(state, 0);
            return 1;
        } else if !woken {
            return close_task(state, scope, slot);
        }
        let cx = Cx {
            state,
            scope,
            threads: CANCEL_THREADS,
            refs: CANCEL_REFS,
        };
        ffi::lua_settop(state, CANCEL_THREADS);
        ffi::lua_pushnumber(state, f64::from(waits));
        ffi::lua_pushnumber(state, order as f64);
        // The lookup can run a metamethod. Inside a function without a
        // continuation it cannot yield.
        ffi::lua_pushcfunctiond(state, look_up, c"cancel".as_ptr());
        ffi::lua_rawgeti_(state, CANCEL_REFS, HOST);
        if woken {
            // The event already chose this task. Offer it to another waiter.
            ffi::lua_pushliteral(state, c"pass");
            ffi::lua_call(state, 2, 1);
            push_ref(cx, EVENTS, slot);
            ffi::lua_callyieldable(state, 1, 0)
        } else {
            ffi::lua_pushliteral(state, c"disarm");
            ffi::lua_call(state, 2, 1);
            ffi::lua_rawgeti_(state, CANCEL_REFS, OWNER);
            push_ref(cx, EVENTS, slot);
            ffi::lua_pushnumber(state, order as f64);
            ffi::lua_callyieldable(state, 3, 0)
        }
    }
}

/// `look_up(table, key) -> value`
unsafe extern "C-unwind" fn look_up(state: *mut lua_State) -> c_int {
    // SAFETY: `cancel_task` passes two arguments.
    unsafe {
        ffi::lua_gettable(state, 1);
        1
    }
}

/// What `cancel` does after the host or the cleanup has returned.
unsafe extern "C-unwind" fn cancelled(state: *mut lua_State, _status: c_int) -> c_int {
    // SAFETY: as for `cancel`. A cancel that called the host left the four
    // values above on the stack. The task may have run, ended or been
    // cancelled by another call, and the scope may have closed.
    unsafe {
        if ffi::lua_gettop(state) == 0 {
            ffi::lua_pushboolean(state, 1);
            return 1;
        }
        let (scope, slot, generation) = named_task(state);
        if (*scope).closed {
            return run_cleanup(state, scope, slot, generation);
        }
        let task = record(scope, slot);
        if task.generation != generation {
            // Another call cancelled it, or it ended.
            ffi::lua_pushboolean(state, 1);
            return 1;
        }
        let waits = ffi::lua_tonumber(state, CANCEL_STATE) as u8;
        let order = ffi::lua_tonumber(state, CANCEL_ORDER) as u64;
        if task.state == waits && task.order == order {
            return close_task(state, scope, slot);
        }
        // It ran while the host waited, and may wait for something else now.
        cancel_task(state, scope, slot)
    }
}

/// Close the coroutine of a queued or waiting task, forget the task and run
/// its cleanup.
unsafe fn close_task(state: *mut lua_State, scope: *mut Scope, slot: u32) -> c_int {
    // SAFETY: as for `cancel_task`. The coroutine is alive until `forget`.
    unsafe {
        let cx = Cx {
            state,
            scope,
            threads: CANCEL_THREADS,
            refs: CANCEL_REFS,
        };
        let task = record(scope, slot);
        let (waits, worker) = (task.state, task.thread);
        let cleans = task.flags & HAS_ABANDON != 0;
        let listens = task.flags & IN_CHANNEL != 0;
        match waits {
            TIMER => (*scope).remove_timer(slot),
            LISTENING => (*scope).listening -= 1,
            _ => {}
        }
        ffi::lua_settop(state, CANCEL_THREADS);
        let listens = listens && waits == READY;
        if listens {
            push_ref(cx, EVENTS, slot);
        }
        if cleans {
            push_ref(cx, ABANDONS, slot);
        }
        let status = ffi::lua_costatus(state, worker);
        let closable = matches!(status, ffi::LUA_COSUS | ffi::LUA_COFIN | ffi::LUA_COERR);
        if closable {
            ffi::lua_resetthread(worker);
        }
        forget(cx, slot);
        if waits == READY {
            // A ready task leaves its queue when the driver reaches it.
            record(scope, slot).state = DROPPED;
        } else {
            (*scope).recycle(slot);
        }
        let list = CANCEL_THREADS + 1;
        if listens && ffi::lua_type(state, list) == ffi::LUA_TTABLE {
            // The task may have held a value of the channel. The one that has
            // waited longest wakes up to hand such values out.
            let top = ffi::lua_gettop(state);
            ffi::lua_pushboolean(state, 1);
            ffi::lua_rawsetfield(state, list, c"freed".as_ptr());
            ffi::lua_rawgetfield(state, list, c"first".as_ptr());
            rouse_from(state, scope, false);
            ffi::lua_settop(state, top);
        }
        if !closable {
            // Something other than this scheduler is running the coroutine.
            // `raise` never returns, so there is nothing to continue.
            let message = if status == ffi::LUA_CORUN {
                c"cannot close running coroutine"
            } else {
                c"cannot close normal coroutine"
            };
            ffi::lua_settop(state, CANCEL_THREADS);
            ffi::lua_rawgeti_(state, CANCEL_REFS, RAISE);
            ffi::lua_pushstring_(state, message.as_ptr());
            ffi::lua_remove(state, CANCEL_REFS);
            ffi::lua_remove(state, CANCEL_REFS);
            return ffi::lua_callyieldable(state, 1, 0);
        }
        if cleans {
            call_cleanup(state)
        } else {
            ffi::lua_pushboolean(state, 1);
            1
        }
    }
}

/// Run the cleanup of a task whose scope closed while its cancellation
/// waited for the host, unless another cancellation did.
unsafe fn run_cleanup(
    state: *mut lua_State,
    scope: *mut Scope,
    slot: u32,
    generation: u32,
) -> c_int {
    // SAFETY: as for `cancelled`. `finish` leaves the cleanups in their table.
    unsafe {
        let cleanups = &mut (*scope).cleanups;
        let Some(index) = cleanups.iter().position(|task| *task == (slot, generation)) else {
            ffi::lua_pushboolean(state, 1);
            return 1;
        };
        cleanups.swap_remove(index);
        let cx = Cx {
            state,
            scope,
            threads: CANCEL_THREADS,
            refs: CANCEL_REFS,
        };
        push_ref(cx, ABANDONS, slot);
        call_cleanup(state)
    }
}

/// Call the cleanup on top of the stack, in the task that cancels.
unsafe fn call_cleanup(state: *mut lua_State) -> c_int {
    // SAFETY: the call leaves an empty stack, by which `cancelled` knows that
    // the cleanup has run.
    unsafe {
        ffi::lua_replace(state, 1);
        ffi::lua_settop(state, 1);
        ffi::lua_callyieldable(state, 0, 0)
    }
}

/// `scope.spawn(callback) -> Handle`
unsafe extern "C-unwind" fn spawn(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as a closure from `open`, with room for twenty
    // stack values.
    unsafe {
        let cx = cx(state);
        let slot = make_task(cx, 1);
        // Most tasks are never cancelled by their handle, and a call that
        // drops it makes none.
        let kept = fino_result_is_used(state);
        if kept {
            push_handle(cx, slot);
        }
        resume(cx, slot, f64::NAN, false);
        c_int::from(kept)
    }
}

/// Queue the function at `callback` for `seconds` from now and return its
/// handle.
unsafe fn delay_by(cx: Cx, seconds: f64, callback: c_int) -> c_int {
    // SAFETY: as for `spawn`.
    unsafe {
        let slot = make_task(cx, callback);
        let kept = fino_result_is_used(cx.state);
        if kept {
            push_handle(cx, slot);
        }
        let now = read_clock(cx);
        schedule(cx, slot, now, seconds, f64::NAN);
        c_int::from(kept)
    }
}

/// `scope.delay(seconds, callback) -> Handle`
unsafe extern "C-unwind" fn delay(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`.
    unsafe {
        let cx = cx(state);
        ffi::lua_settop(state, 2);
        if ffi::lua_type(state, 1) != ffi::LUA_TNUMBER {
            refuse_duration(cx, 1);
        }
        let seconds = ffi::lua_tonumber(state, 1);
        if !in_range(seconds) {
            raise(cx, DURATION_RANGE);
        }
        delay_by(cx, seconds, 2)
    }
}

/// `scope.defer(callback) -> Handle`
unsafe extern "C-unwind" fn defer(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`.
    unsafe {
        ffi::lua_settop(state, 1);
        delay_by(cx(state), 0.0, 1)
    }
}

/// Whether the running coroutine is a task of the scope.
unsafe fn is_task(cx: Cx) -> bool {
    // SAFETY: `make_task` stores a task's slot as its coroutine's thread
    // data, and `owns` trusts it only if the record names that coroutine.
    unsafe {
        cx.state == (*cx.scope).active
            || (*cx.scope).owns(cx.state, ffi::lua_getthreaddata(cx.state))
    }
}

/// `scope.wait(seconds?) -> elapsed`
///
/// A provider module passes its host event in place of a duration, and may
/// add a function to call if the task is cancelled while it waits.
unsafe extern "C-unwind" fn wait(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`. The yield hands the stack's top values to
    // `resume`, which reads what kind of wait this was from the scope.
    unsafe {
        let cx = cx(state);
        let scope = cx.scope;
        if !is_task(cx) {
            raise(cx, c"scope.wait requires a task owned by this scope");
        }
        if ffi::lua_isyieldable(state) == 0 {
            raise(
                cx,
                c"scope.wait needs a yieldable callback; put task.with_timeout around task.scope",
            );
        }
        let seconds = match ffi::lua_type(state, 1) {
            ffi::LUA_TNUMBER => ffi::lua_tonumber(state, 1),
            ffi::LUA_TNONE | ffi::LUA_TNIL => 0.0,
            ffi::LUA_TBOOLEAN if ffi::lua_toboolean(state, 1) == 0 => 0.0,
            ffi::LUA_TUSERDATA | ffi::LUA_TLIGHTUSERDATA => {
                ffi::lua_settop(state, 2);
                (*scope).yielded = EVENT;
                (*scope).yielder = state;
                return ffi::lua_yield(state, 2);
            }
            _ => refuse_duration(cx, 1),
        };
        if !in_range(seconds) {
            raise(cx, DURATION_RANGE);
        }
        (*scope).yielded = WAIT;
        (*scope).yielder = state;
        (*scope).duration = seconds;
        ffi::lua_yield(state, 0)
    }
}

/// `listen(waiter, seconds?, cleanup)`: wait until `rouse` ends the wait or the
/// time is up. `task-channel.luau` alone calls this.
unsafe extern "C-unwind" fn listen(state: *mut lua_State) -> c_int {
    // SAFETY: as for `wait`.
    unsafe {
        let cx = cx(state);
        let scope = cx.scope;
        if !is_task(cx) {
            raise(cx, c"channel wait requires a task owned by this scope");
        }
        if ffi::lua_isyieldable(state) == 0 {
            raise(cx, c"channel wait needs a yieldable callback");
        }
        ffi::lua_settop(state, 3);
        ffi::luaL_checktype(state, 1, ffi::LUA_TTABLE);
        ffi::luaL_checktype(state, 3, ffi::LUA_TFUNCTION);
        let seconds = if ffi::lua_type(state, 2) == ffi::LUA_TNIL {
            f64::NAN
        } else {
            let seconds = ffi::luaL_checknumber(state, 2);
            if !in_range(seconds) {
                raise(cx, DURATION_RANGE);
            }
            seconds
        };
        ffi::lua_remove(state, 2);
        (*scope).yielded = LISTEN;
        (*scope).yielder = state;
        (*scope).duration = seconds;
        ffi::lua_yield(state, 2)
    }
}

/// `rouse(slot, order) -> order?`: end a wait of `listen`. Returns the arrival
/// number under which the task is queued now, or nil if that wait is over.
unsafe extern "C-unwind" fn rouse(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`. Nothing here runs Luau.
    unsafe {
        let scope = cx(state).scope;
        let slot = ffi::luaL_checknumber(state, 1);
        let order = ffi::luaL_checknumber(state, 2);
        match (*scope).rouse(slot, order) {
            Some(order) => ffi::lua_pushnumber(state, order as f64),
            None => ffi::lua_pushnil(state),
        }
        1
    }
}

/// End the wait of the table on top of the stack and, if `all`, of those behind
/// it, which its field `after` leads to. Without `all`, end the first wait that
/// still stands, unless one before it has ended and its task did not run yet.
/// A table whose wait ends learns the new arrival number, and `roused` is set.
/// Leaves one value in the table's place.
unsafe fn rouse_from(state: *mut lua_State, scope: *mut Scope, all: bool) {
    // SAFETY: the stack has room for two more values. Nothing here runs Luau.
    unsafe {
        let top = ffi::lua_gettop(state);
        while ffi::lua_type(state, top) == ffi::LUA_TTABLE {
            ffi::lua_rawgetfield(state, top, c"slot".as_ptr());
            ffi::lua_rawgetfield(state, top, c"order".as_ptr());
            let slot = ffi::lua_tonumber(state, top + 1);
            let order = ffi::lua_tonumber(state, top + 2);
            let waits = (*scope).waits(slot, order).is_some();
            if let Some(order) = (*scope).rouse(slot, order) {
                ffi::lua_pushnumber(state, order as f64);
                ffi::lua_rawsetfield(state, top, c"order".as_ptr());
                ffi::lua_pushboolean(state, 1);
                ffi::lua_rawsetfield(state, top, c"roused".as_ptr());
            }
            if waits && !all {
                break;
            }
            ffi::lua_rawgetfield(state, top, c"after".as_ptr());
            ffi::lua_replace(state, top);
            ffi::lua_settop(state, top);
        }
    }
}

/// `rouse_all(waiter?)`: `rouse_from` for `close`.
unsafe extern "C-unwind" fn rouse_all(state: *mut lua_State) -> c_int {
    // SAFETY: as for `rouse`.
    unsafe {
        let scope = cx(state).scope;
        ffi::lua_settop(state, 1);
        rouse_from(state, scope, true);
        0
    }
}

/// `waits(slot, order) -> boolean`: whether the task still is where `listen`
/// or `rouse` put it, and can go on from there.
unsafe extern "C-unwind" fn waits(state: *mut lua_State) -> c_int {
    // SAFETY: as for `rouse`.
    unsafe {
        let scope = cx(state).scope;
        let slot = ffi::luaL_checknumber(state, 1);
        let order = ffi::luaL_checknumber(state, 2);
        ffi::lua_pushboolean(state, c_int::from((*scope).waits(slot, order).is_some()));
        1
    }
}

/// `listeners(scope) -> (listen, rouse, rouse_all, waits)?`: what a channel
/// needs of the scope that `open` made. Returns nothing for any other value.
unsafe extern "C-unwind" fn listeners(state: *mut lua_State) -> c_int {
    // SAFETY: `wait` is only ever a closure from `open`, whose four upvalues
    // are those of every function of the scope. The stack has room for all.
    unsafe {
        ffi::lua_settop(state, 1);
        if ffi::lua_type(state, 1) != ffi::LUA_TTABLE {
            return 0;
        }
        ffi::lua_rawgetfield(state, 1, c"wait".as_ptr());
        let entry = ffi::lua_tocfunction(state, 2);
        if !entry.is_some_and(|entry| ptr::fn_addr_eq(entry, wait as ffi::lua_CFunction)) {
            return 0;
        }
        for index in 1..=4 {
            ffi::lua_getupvalue(state, 2, index);
        }
        let functions: [(ffi::lua_CFunction, &CStr); 4] = [
            (listen, c"listen"),
            (rouse, c"rouse"),
            (rouse_all, c"rouse_all"),
            (waits, c"waits"),
        ];
        for (entry, name) in functions {
            for index in 3..=6 {
                ffi::lua_pushvalue(state, index);
            }
            ffi::lua_pushcclosurek(state, entry, name.as_ptr(), 4, None);
        }
        4
    }
}

/// `scope.cancel() -> boolean`
unsafe extern "C-unwind" fn cancel_scope(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`.
    unsafe {
        let scope = cx(state).scope;
        let open = !(*scope).cancelled && !(*scope).closed;
        if open {
            (*scope).cancelled = true;
        }
        ffi::lua_pushboolean(state, c_int::from(open));
        1
    }
}

/// `scope.resource_owner() -> owner`
unsafe extern "C-unwind" fn resource_owner(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`.
    unsafe {
        let cx = cx(state);
        let scope = cx.scope;
        if (*scope).cancelled || (*scope).closed {
            raise(cx, SCOPE_CLOSED);
        }
        if !is_task(cx) {
            raise(cx, c"scope resources require a task owned by this scope");
        }
        if ffi::lua_rawgeti_(state, REFS, OWNER) == ffi::LUA_TNIL {
            raise(cx, c"task scope has no host resource owner");
        }
        1
    }
}

/// `run(root | fired) -> waiting, deadline?`
///
/// The first call takes the function to run as the scope's first task. Then
/// this runs every task that is due. It returns true when the host has to
/// wait, until `deadline` or, without one, for an event. The host's answer is
/// the argument of the next call: how many event slots it stored in `fired`.
/// It returns false when no task is left or the scope is cancelled.
unsafe extern "C-unwind" fn run(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`. Every step leaves the stack as it found it, so
    // the loop never outgrows the room Luau gave this function.
    unsafe {
        let mut cx = cx(state);
        let scope = cx.scope;
        ffi::lua_settop(state, 1);
        // The loop reaches this table at every task's end, and a stack slot
        // is quicker to read than an upvalue.
        ffi::lua_pushvalue(state, THREADS);
        cx.threads = 2;
        let mut chosen = None;
        match std::mem::replace(&mut (*scope).pending, Pending::Closed) {
            Pending::Start => {
                let root = make_task(cx, 1);
                resume(cx, root, f64::NAN, true);
            }
            Pending::Events => wake(cx, 1),
            Pending::Turn(job) => {
                // Woken tasks queue behind the work that is already due.
                wake(cx, 1);
                chosen = (*scope).still_queued(job).then_some(job);
            }
            Pending::Deadline(mut job) => {
                job.now = read_clock(cx);
                (*scope).fresh = false;
                if !(*scope).cancelled && (*scope).still_queued(job) {
                    if job.now < record(scope, job.slot).deadline {
                        raise(cx, c"task clock returned before the deadline");
                    }
                    chosen = Some(job);
                }
            }
            Pending::Closed => raise(cx, SCOPE_CLOSED),
        }
        let has_events = (*scope).has_events;
        while !(*scope).cancelled && !(*scope).closed {
            let job = match chosen.take() {
                Some(job) => job,
                None => {
                    let Some(mut job) = (*scope).choose() else {
                        if (*scope).parked.is_empty() || !has_events {
                            if (*scope).listening > 0 {
                                raise_plain(state, STUCK);
                            }
                            break;
                        }
                        // Only a host event can make progress.
                        (*scope).turns = 0;
                        (*scope).pending = Pending::Events;
                        ffi::lua_pushboolean(state, 1);
                        return 1;
                    };
                    // A task that just waited read the clock a moment ago.
                    if (*scope).fresh {
                        job.now = (*scope).last_time;
                        (*scope).fresh = false;
                    } else {
                        job.now = read_clock(cx);
                        if !(*scope).still_queued(job) {
                            continue;
                        }
                    }
                    let deadline = record(scope, job.slot).deadline;
                    let wait = if job.now < deadline {
                        (*scope).turns = 0;
                        Some(if has_events {
                            (Pending::Events, deadline)
                        } else {
                            (Pending::Deadline(job), deadline)
                        })
                    } else if has_events {
                        (*scope).turns += 1;
                        if (*scope).turns >= EVENT_TURN {
                            (*scope).turns = 0;
                            Some((Pending::Turn(job), job.now))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((pending, until)) = wait {
                        (*scope).pending = pending;
                        ffi::lua_pushboolean(state, 1);
                        ffi::lua_pushnumber(state, until);
                        return 2;
                    }
                    job
                }
            };
            (*scope).fresh = false;
            if job.state == READY {
                (*scope).cursor += 1;
            } else {
                (*scope).remove_timer(job.slot);
            }
            let started = record(scope, job.slot).started;
            resume(cx, job.slot, job.now - started, true);
        }
        ffi::lua_pushboolean(state, 0);
        1
    }
}

/// `finish() -> cancelled`: close the scope and every task it still holds.
unsafe extern "C-unwind" fn finish(state: *mut lua_State) -> c_int {
    // SAFETY: as for `spawn`. A coroutine is alive while its record names
    // it. Storing `false` in its place in the table cannot raise, and nor
    // can anything else while `tasks` is live.
    unsafe {
        let cx = cx(state);
        let scope = cx.scope;
        if !(*scope).closed {
            (*scope).closed = true;
            (*scope).active = ptr::null_mut();
            (*scope).pending = Pending::Closed;
            let tasks = std::mem::take(&mut (*scope).tasks);
            for (slot, task) in tasks.iter().enumerate() {
                let worker = task.thread;
                if worker.is_null() {
                    continue;
                }
                if task.flags & HAS_ABANDON != 0 {
                    // A `cancel` may be waiting for the host.
                    let named = (slot as u32, task.generation);
                    (*scope).cleanups.push(named);
                }
                ffi::lua_setthreaddata(worker, ptr::null_mut());
                // One that runs stays in the table until it returns to the
                // `resume` that relies on it.
                if ffi::lua_costatus(state, worker) == ffi::LUA_COSUS {
                    ffi::lua_resetthread(worker);
                    ffi::lua_pushboolean(state, 0);
                    ffi::lua_rawseti_(state, THREADS, slot as c_int + 1);
                }
            }
            ffi::lua_rawgeti_(state, REFS, EVENTS);
            ffi::lua_cleartable(state, -1);
            let scope = &mut *scope;
            scope.position = Vec::new();
            scope.free = Vec::new();
            scope.current = Vec::new();
            scope.cursor = 0;
            scope.incoming = Vec::new();
            scope.heap = Vec::new();
            scope.parked = HashMap::default();
        }
        ffi::lua_pushboolean(state, c_int::from((*scope).cancelled));
        1
    }
}

/// `open(clock, events?, owner?, fired) -> scope, run, finish`
unsafe extern "C-unwind" fn open(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as the closure `new` made, with room for
    // twenty stack values. The scope's userdata owns the record and drops it
    // when the last function of the scope is collected. Those functions hold
    // the `refs` table, which holds every value the record points into: the
    // VM's shared record and the standard clock's reading.
    unsafe {
        const SHARED: c_int = ffi::lua_upvalueindex(1);
        const SCOPES_UP: c_int = ffi::lua_upvalueindex(2);
        ffi::lua_settop(state, 4);
        ffi::luaL_checktype(state, 4, ffi::LUA_TTABLE);
        // 5: refs
        ffi::lua_createtable(state, REFS_LEN, 0);
        for (index, place) in [(1, CLOCK), (2, HOST), (3, OWNER), (4, FIRED)] {
            ffi::lua_pushvalue(state, index);
            ffi::lua_rawseti_(state, 5, place);
        }
        for place in [EVENTS, ABANDONS] {
            ffi::lua_createtable(state, 0, 0);
            ffi::lua_rawseti_(state, 5, place);
        }
        for (upvalue, place) in [(3, RAISE), (4, CHECK_DURATION), (5, TRACEBACK)] {
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(upvalue));
            ffi::lua_rawseti_(state, 5, place);
        }
        ffi::lua_pushvalue(state, SHARED);
        ffi::lua_rawseti_(state, 5, SHARED_REF);
        // The standard clock is read without a call. Its table is frozen, so
        // `now` stays what it is here. Any other clock is asked for its `now`
        // at every reading.
        let mut reading = ptr::null();
        if ffi::lua_type(state, 1) == ffi::LUA_TTABLE && ffi::lua_getreadonly(state, 1) != 0 {
            ffi::lua_rawgetfield(state, 1, c"now".as_ptr());
            reading = task_clock::reading(state, -1);
            ffi::lua_rawseti_(state, 5, STANDARD_NOW);
        }
        // 6: threads
        ffi::lua_createtable(state, 0, 0);
        ffi::lua_pushvalue(state, 6);
        ffi::lua_rawseti_(state, 5, THREADS_REF);
        // 7: the scope's record
        let has_events = ffi::lua_type(state, 2) != ffi::LUA_TNIL;
        let shared = ffi::lua_touserdata(state, SHARED).cast::<Shared>();
        let scope = ffi::lua_newuserdata_t(state, Scope::new(shared, reading, has_events));
        ffi::lua_pushvalue(state, 5);
        ffi::lua_setmetatable(state, 7);

        let function = |entry: ffi::lua_CFunction, name: &CStr| {
            ffi::lua_pushvalue(state, 7);
            ffi::lua_pushvalue(state, 6);
            ffi::lua_pushvalue(state, 5);
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(6));
            ffi::lua_pushcclosurek(state, entry, name.as_ptr(), 4, None);
        };
        // 8: the scope a script sees
        ffi::lua_createtable(state, 0, 6);
        let fields: [(ffi::lua_CFunction, &CStr); 6] = [
            (spawn, c"spawn"),
            (defer, c"defer"),
            (delay, c"delay"),
            (wait, c"wait"),
            (cancel_scope, c"cancel"),
            (resource_owner, c"resource_owner"),
        ];
        for (entry, name) in fields {
            function(entry, name);
            ffi::lua_rawsetfield(state, 8, name.as_ptr());
        }
        ffi::lua_setreadonly(state, 8, 1);
        ffi::lua_pushlightuserdata(state, scope.cast());
        ffi::lua_pushvalue(state, 8);
        ffi::lua_rawset(state, SCOPES_UP);

        function(run, c"run");
        function(finish, c"finish");
        3
    }
}

/// `current_scope() -> Scope?`
unsafe extern "C-unwind" fn current_scope(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as the closure `new` made. The scope pointer
    // is only a key. The scope whose task runs is in the table, and an entry
    // goes when its scope is collected.
    unsafe {
        let shared = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(1)).cast::<Shared>();
        if shared.task.get() == state && !shared.scope.get().is_null() {
            ffi::lua_pushlightuserdata(state, shared.scope.get());
            ffi::lua_rawget(state, ffi::lua_upvalueindex(2));
        } else {
            ffi::lua_pushnil(state);
        }
        1
    }
}

/// `new(raise, check_duration, traceback) -> open, current_scope, listeners`
///
/// `@fino/task` passes the functions through which the core raises its
/// errors, so they carry that module's name as they always have.
unsafe extern "C-unwind" fn new(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this with room for twenty stack values. The
    // userdata owns the shared record. `open` and `current_scope` hold it as
    // an upvalue and every scope in its `refs` table.
    unsafe {
        ffi::lua_settop(state, 3);
        for argument in 1..=3 {
            ffi::luaL_checktype(state, argument, ffi::LUA_TFUNCTION);
        }
        // 4: the shared record, 5: the scopes that are open
        ffi::lua_newuserdata_t(
            state,
            Shared {
                task: Cell::new(ptr::null_mut()),
                scope: Cell::new(ptr::null_mut()),
            },
        );
        ffi::lua_createtable(state, 0, 0);
        // The values are weak, so a scope is not kept here.
        ffi::lua_createtable(state, 0, 1);
        ffi::lua_pushliteral(state, c"v");
        ffi::lua_rawsetfield(state, -2, c"__mode".as_ptr());
        ffi::lua_setmetatable(state, 5);
        for index in [4, 5, 1, 2, 3] {
            ffi::lua_pushvalue(state, index);
        }
        ffi::lua_pushliteral(state, c"cancel");
        ffi::lua_pushcclosurek(state, open, c"open".as_ptr(), 6, None);
        ffi::lua_pushvalue(state, 4);
        ffi::lua_pushvalue(state, 5);
        ffi::lua_pushcclosurek(state, current_scope, c"current_scope".as_ptr(), 2, None);
        ffi::lua_pushcclosurek(state, listeners, c"listeners".as_ptr(), 0, None);
        3
    }
}

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    // SAFETY: the closure leaves one value, the function, on the stack mlua
    // gave it.
    let new: Function = unsafe {
        lua.exec_raw((), |state| {
            ffi::lua_pushcclosurek(state, new, c"new".as_ptr(), 0, None);
        })
    }?;
    exports.raw_set("new", new)?;
    exports.set_readonly(true);
    Ok(exports)
}
