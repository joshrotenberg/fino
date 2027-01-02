use std::{
    cell::OnceCell,
    ffi::c_int,
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{AnyUserData, Error, Function, Lua, MultiValue, Table, Value, ffi};

use crate::{
    InterruptHandle,
    event_loop::{EventLoop, InterruptWatch, Signal, WakeQueue},
    scoped_call,
    task_resources::ResourceOwner,
};

/// The longest the loop sleeps before it looks at the interrupt handle again
/// when it cannot watch the handle. This bounds how late an idle scope
/// notices a request from another thread. A signal delivered to the loop's
/// own thread and an operation deadline both end the sleep at once.
const INTERRUPT_CHECK: Duration = Duration::from_millis(50);

/// The longest sleep of a loop that watches its interrupt handle. A request
/// ends the sleep, so this only keeps the timeout within the poller's range.
const WATCHED_CHECK: Duration = Duration::from_secs(3600);

/// The interrupt handle of one clock and its place on the thread's loop,
/// which is made the first time a scope waits.
struct Interrupts {
    handle: InterruptHandle,
    watch: OnceCell<Option<InterruptWatch>>,
}

impl Interrupts {
    fn new(handle: InterruptHandle) -> Rc<Self> {
        Rc::new(Self {
            handle,
            watch: OnceCell::new(),
        })
    }

    /// How long a loop may sleep between checks of the handle.
    fn check_interval(&self) -> Duration {
        let watch = self.watch.get_or_init(|| InterruptWatch::new(&self.handle));
        if watch.is_some() {
            WATCHED_CHECK
        } else {
            INTERRUPT_CHECK
        }
    }
}

fn invalid_deadline() -> Error {
    Error::runtime("task clock deadline must be finite and non-negative")
}

/// How often a scope looks for events and interruption when its thread has
/// no event loop, or had none when the scope began, because the system
/// refused it a poller.
const FALLBACK_POLL: Duration = Duration::from_millis(5);

/// Run the thread's event loop until `deadline` seconds after `origin`, or
/// until `queue` holds a fired event. Without a deadline only an event ends
/// the wait. A deadline that has passed still gives the loop one turn.
fn wait(
    interrupts: &Interrupts,
    origin: Instant,
    deadline: Option<f64>,
    queue: Option<&WakeQueue>,
) -> mlua::Result<()> {
    if deadline.is_some_and(|deadline| !deadline.is_finite() || deadline < 0.0) {
        return Err(invalid_deadline());
    }
    // The thread may have a loop by now even if its scope began without
    // one, and a provider opened since then is served only when the loop
    // turns. Events still reach a queue made without a loop through its list
    // alone, so such a scope turns the loop in short steps and looks.
    let event_loop = EventLoop::current().ok();
    let polled = event_loop.is_none() || queue.is_some_and(|queue| !queue.wakes_loop());
    let woken = || queue.is_some_and(|queue| !queue.is_empty());
    let interrupt = &interrupts.handle;
    let check = if polled {
        FALLBACK_POLL
    } else {
        interrupts.check_interval()
    };
    let mut turned = false;
    loop {
        interrupt.check()?;
        if woken() {
            return Ok(());
        }
        let remaining = match deadline {
            Some(deadline) => {
                let remaining = deadline - origin.elapsed().as_secs_f64();
                if remaining <= 0.0 {
                    if turned {
                        return Ok(());
                    }
                    Duration::ZERO
                } else {
                    Duration::try_from_secs_f64(remaining).unwrap_or(check)
                }
            }
            None => check,
        };
        match &event_loop {
            Some(event_loop) => {
                event_loop.turn(InterruptHandle::bound_wait(remaining.min(check)), woken)
            }
            None => std::thread::sleep(InterruptHandle::bound_wait(remaining.min(check))),
        }
        turned = true;
    }
}

fn events(lua: &Lua, interrupts: Rc<Interrupts>, origin: Instant) -> mlua::Result<Table> {
    let events = lua.create_table()?;
    events.raw_set(
        "arm",
        lua.create_function(|_, (owner, event, slot): (AnyUserData, AnyUserData, u64)| {
            let owner = owner.borrow::<ResourceOwner>()?;
            Ok(event.borrow::<Signal>()?.arm(owner.wake_queue(), slot))
        })?,
    )?;
    events.raw_set(
        "disarm",
        lua.create_function(|_, (owner, event, slot): (AnyUserData, AnyUserData, u64)| {
            let owner = owner.borrow::<ResourceOwner>()?;
            let event = event.borrow::<Signal>()?;
            if !event.disarm(owner.wake_queue(), slot) {
                // The event had already chosen this task, which will not
                // run. A wake-up meant for one waiter goes to the next.
                event.notify();
            }
            Ok(())
        })?,
    )?;
    events.raw_set(
        "pass",
        lua.create_function(|_, event: AnyUserData| {
            event.borrow::<Signal>()?.notify();
            Ok(())
        })?,
    )?;
    events.raw_set(
        "wait",
        lua.create_function(
            move |_, (owner, deadline, fired): (AnyUserData, Option<f64>, Table)| {
                let owner = owner.borrow::<ResourceOwner>()?;
                let queue = owner.wake_queue();
                wait(&interrupts, origin, deadline, Some(queue))?;
                queue.drain(&fired)
            },
        )?,
    )?;
    events.set_readonly(true);
    Ok(events)
}

/// What the clock's `now` reads.
pub(crate) struct Reading {
    interrupt: InterruptHandle,
    origin: Instant,
}

impl Reading {
    /// The clock's reading while no interrupt is requested and no deadline
    /// runs. Otherwise `None`, and the caller calls `now`, which raises the
    /// typed error.
    #[inline]
    pub(crate) fn quiet(&self) -> Option<f64> {
        self.interrupt
            .is_quiet()
            .then(|| self.origin.elapsed().as_secs_f64())
    }
}

/// Marks the standard clock's `now`. Only this module can make a light
/// userdata of this address, so a function that carries one is that `now`.
static STANDARD_NOW: u8 = 0;

/// The reading behind the function at `index`, or null when that value is
/// not the standard clock's `now`. The pointer is valid while the function is
/// alive.
///
/// # Safety
///
/// `state` must be a live Luau state with a value at `index` and room for one
/// more.
pub(crate) unsafe fn reading(state: *mut ffi::lua_State, index: c_int) -> *const Reading {
    // SAFETY: the calls below only read the value at `index` and its
    // upvalues. `now_function` gives a closure of `now` a `Reading` as its
    // first upvalue and the marker as its third, and nothing else can make a
    // light userdata with the marker's address.
    unsafe {
        let Some(function) = ffi::lua_tocfunction(state, index) else {
            return std::ptr::null();
        };
        if !std::ptr::fn_addr_eq(function, now as ffi::lua_CFunction)
            || ffi::lua_getupvalue(state, index, 3).is_null()
        {
            return std::ptr::null();
        }
        let marked =
            ffi::lua_tolightuserdata(state, -1) == (&raw const STANDARD_NOW).cast_mut().cast();
        ffi::lua_pop(state, 1);
        if !marked || ffi::lua_getupvalue(state, index, 1).is_null() {
            return std::ptr::null();
        }
        let reading = ffi::lua_touserdata(state, -1).cast::<Reading>();
        ffi::lua_pop(state, 1);
        reading
    }
}

/// `now() -> seconds`, as a plain Luau C function.
///
/// A scheduler reads the clock at every task switch, and a checked mlua call
/// costs several times what the reading does. While no interrupt is
/// requested and no deadline runs, this returns the reading itself.
/// Otherwise it calls the checked function, which raises the typed error.
unsafe extern "C-unwind" fn now(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this as the closure `now_function` made, whose first
    // upvalue is a `Reading` and whose second is the checked function. Luau
    // raises by unwinding, and no value with a destructor is live across the
    // call that can raise.
    unsafe {
        let reading = &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(1)).cast::<Reading>();
        if reading.interrupt.is_quiet() {
            ffi::lua_pushnumber(state, reading.origin.elapsed().as_secs_f64());
        } else {
            ffi::lua_pushvalue(state, ffi::lua_upvalueindex(2));
            ffi::lua_call(state, 0, 1);
        }
        1
    }
}

fn now_function(lua: &Lua, interrupt: InterruptHandle, origin: Instant) -> mlua::Result<Function> {
    let reading = Reading {
        interrupt: interrupt.clone(),
        origin,
    };
    let checked = lua.create_function(move |_, ()| {
        interrupt.check()?;
        Ok(origin.elapsed().as_secs_f64())
    })?;
    // SAFETY: mlua gives the closure a stack that holds `checked` and has
    // room for three more values. It leaves one value, the new function. The
    // userdata owns the `Reading` and drops it when the function is collected.
    unsafe {
        lua.exec_raw(checked, |state| {
            ffi::lua_newuserdata_t(state, reading);
            ffi::lua_insert(state, -2);
            ffi::lua_pushlightuserdata(state, (&raw const STANDARD_NOW).cast_mut().cast());
            ffi::lua_pushcclosurek(state, now, c"now".as_ptr(), 3, None);
        })
    }
}

/// Build the standard scope clock. Its waits run the thread's event loop, so
/// a sleeping scope still observes interruption, deadlines and provider I/O.
pub(crate) fn module(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let origin = Instant::now();
    let timed_interrupt = interrupt.clone();
    let clock = lua.create_table()?;
    clock.raw_set(
        "with_resources",
        scoped_call::function(lua, crate::task_resources::with_resources)?,
    )?;
    clock.raw_set(
        "with_timeout",
        scoped_call::function(lua, move |lua, (seconds, callback): (Value, Function)| {
            let invalid = || Error::runtime("task timeout must be a finite, non-negative duration");
            let seconds = match seconds {
                Value::Integer(seconds) => seconds as f64,
                Value::Number(seconds) => seconds,
                _ => return Err(invalid()),
            };
            let duration = Duration::try_from_secs_f64(seconds).map_err(|_| invalid())?;
            let deadline = Instant::now().checked_add(duration).ok_or_else(invalid)?;
            timed_interrupt.run_script_deadline(deadline, || {
                scoped_call::call::<MultiValue>(lua, &callback, ())
            })
        })?,
    )?;
    clock.raw_set("now", now_function(lua, interrupt.clone(), origin)?)?;
    let interrupts = Interrupts::new(interrupt);
    clock.raw_set("events", events(lua, interrupts.clone(), origin)?)?;
    clock.raw_set(
        "wait_until",
        lua.create_function(move |_, deadline: f64| {
            wait(&interrupts, origin, Some(deadline), None)
        })?,
    )?;
    clock.set_readonly(true);
    Ok(clock)
}

#[cfg(test)]
mod tests {
    use mlua::Lua;

    use super::*;
    #[cfg(feature = "host")]
    use crate::{InlineLanguage, event_loop, install_tcp, load_inline, standard_context};

    #[test]
    fn a_cancelled_waiter_that_was_already_chosen_passes_the_event_on() -> mlua::Result<()> {
        let lua = Lua::new();
        let clock = module(&lua, InterruptHandle::default())?;
        let signal = Signal::default();
        let fire = signal.clone();
        let notify = lua.create_function(move |_, ()| {
            fire.notify();
            Ok(())
        })?;
        lua.load(
            r#"
local clock, signal, notify = ...
clock.with_resources(function(owner)
    local events = clock.events
    assert(not events.arm(owner, signal, 1))
    assert(not events.arm(owner, signal, 2))
    -- The event chooses the first waiter, whose task is cancelled before
    -- the scheduler collects the wake-up.
    notify()
    events.disarm(owner, signal, 1)
    local fired = {}
    local count = events.wait(owner, nil, fired)
    table.sort(fired)
    assert(count == 2 and fired[1] == 1 and fired[2] == 2, `{count} slots fired`)
    -- A waiter that was not chosen is withdrawn without a wake-up.
    assert(not events.arm(owner, signal, 3))
    events.disarm(owner, signal, 3)
    assert(not events.arm(owner, signal, 4))
end)
"#,
        )
        .call::<()>((clock, signal, notify))
    }

    #[test]
    fn now_reads_the_clock_and_raises_what_the_handle_has_pending() -> mlua::Result<()> {
        use crate::{DeadlineExceeded, Interrupted};

        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let clock = module(&lua, interrupt.clone())?;
        let now: Function = clock.get("now")?;
        let first: f64 = now.call(())?;
        std::thread::sleep(Duration::from_millis(2));
        let second: f64 = now.call(())?;
        assert!(
            first >= 0.0 && second >= first + 0.002,
            "{first} then {second}"
        );

        // A request made while the operation runs is raised by the next
        // reading.
        let mut raised = None;
        let _ = interrupt.run(|| {
            now.call::<f64>(())?;
            assert!(interrupt.request());
            raised = now.call::<f64>(()).err();
            Ok(())
        });
        let raised = raised.expect("a reading after a request raises");
        assert!(raised.downcast_ref::<Interrupted>().is_some(), "{raised}");
        now.call::<f64>(())?;

        let raised = interrupt
            .run_until(Instant::now() + Duration::from_millis(20), || {
                now.call::<f64>(())?;
                std::thread::sleep(Duration::from_millis(25));
                now.call::<f64>(())
            })
            .unwrap_err();
        assert!(
            raised.downcast_ref::<DeadlineExceeded>().is_some(),
            "{raised}"
        );
        // Scripts reach the same function, with the same errors.
        let mut caught = String::new();
        let _ = interrupt.run(|| {
            caught = lua
                .load(
                    r#"
local now, request = ...
assert(type(now()) == "number")
request()
local ok, raised = pcall(now)
assert(not ok)
return tostring(raised)
"#,
                )
                .call((
                    now.clone(),
                    lua.create_function({
                        let interrupt = interrupt.clone();
                        move |_, ()| Ok(interrupt.request())
                    })?,
                ))?;
            Ok(())
        });
        assert!(caught.contains("interrupted"), "{caught}");
        Ok(())
    }

    #[test]
    #[cfg(feature = "host")]
    fn a_thread_without_a_poller_still_runs_timers_and_provider_events() {
        let run = || -> mlua::Result<()> {
            event_loop::UNAVAILABLE.set(true);
            let lua = Lua::new();
            let ctx = standard_context(&lua, InterruptHandle::default())?;
            install_tcp(&lua, &ctx)?;
            load_inline(
                &lua,
                InlineLanguage::Luau,
                r#"
local ctx = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.scope(ctx, function(scope)
    assert(scope.wait(0.02) >= 0.02)
    local listener = tcp.listen(ctx, scope)
    scope.spawn(function()
        local peer = listener.accept()
        peer.write(assert(peer.read()))
        peer.close()
    end)
    local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
    stream.write("ping")
    assert(stream.read() == "ping")
end)
"#,
            )?
            .call::<()>(ctx)
        };
        // The switch is per thread, so other tests keep their loops.
        let result = std::thread::spawn(move || run().map_err(|error| error.to_string()))
            .join()
            .unwrap();
        assert_eq!(result, Ok(()));
    }

    #[test]
    #[cfg(feature = "host")]
    fn a_scope_begun_without_a_poller_serves_providers_once_there_is_one() {
        let run = || -> mlua::Result<()> {
            event_loop::UNAVAILABLE.set(true);
            let lua = Lua::new();
            let interrupt = InterruptHandle::default();
            let ctx = standard_context(&lua, interrupt.clone())?;
            install_tcp(&lua, &ctx)?;
            let recover = lua.create_function(|_, ()| {
                event_loop::UNAVAILABLE.set(false);
                Ok(())
            })?;
            let script = load_inline(
                &lua,
                InlineLanguage::Luau,
                r#"
local ctx, recover = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.scope(ctx, function(scope)
    assert(scope.wait(0.02) >= 0.02)
    -- The system has a poller to give from here on, so these sockets are
    -- watched on a loop that this scope has to turn.
    recover()
    local listener = tcp.listen(ctx, scope)
    scope.spawn(function()
        local peer = listener.accept()
        peer.write(assert(peer.read()))
        peer.close()
    end)
    local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
    stream.write("ping")
    assert(stream.read() == "ping")
    assert(scope.wait(0.02) >= 0.02)
end)
"#,
            )?;
            let deadline = Instant::now() + Duration::from_secs(10);
            interrupt.run_until(deadline, || script.call::<()>((ctx, recover)))
        };
        let result = std::thread::spawn(move || run().map_err(|error| error.to_string()))
            .join()
            .unwrap();
        assert_eq!(result, Ok(()));
    }
}
