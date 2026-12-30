use std::time::{Duration, Instant};

use mlua::{AnyUserData, Error, Function, Lua, MultiValue, Table, Value};

use crate::{
    InterruptHandle,
    event_loop::{EventLoop, Signal, WakeQueue},
    task_resources::ResourceOwner,
};

/// The longest the loop sleeps before it looks at the interrupt handle again.
/// A request from another thread sets a flag and has no way to wake the loop,
/// so this bounds how late an idle scope notices it. A signal delivered to the
/// loop's own thread and an operation deadline both end the sleep at once.
const INTERRUPT_CHECK: Duration = Duration::from_millis(50);

fn invalid_deadline() -> Error {
    Error::runtime("task clock deadline must be finite and non-negative")
}

fn loop_error(error: std::io::Error) -> Error {
    Error::runtime(format!("task clock event loop: {error}"))
}

/// Run the thread's event loop until `deadline` seconds after `origin`, or
/// until `queue` holds a fired event. Without a deadline only an event ends
/// the wait. A deadline that has passed still gives the loop one turn.
fn wait(
    interrupt: &InterruptHandle,
    origin: Instant,
    deadline: Option<f64>,
    queue: Option<&WakeQueue>,
) -> mlua::Result<()> {
    if deadline.is_some_and(|deadline| !deadline.is_finite() || deadline < 0.0) {
        return Err(invalid_deadline());
    }
    let event_loop = EventLoop::current().map_err(loop_error)?;
    let woken = || queue.is_some_and(|queue| !queue.is_empty());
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
                    Duration::try_from_secs_f64(remaining).unwrap_or(INTERRUPT_CHECK)
                }
            }
            None => INTERRUPT_CHECK,
        };
        event_loop.turn(
            InterruptHandle::bound_wait(remaining.min(INTERRUPT_CHECK)),
            woken,
        );
        turned = true;
    }
}

fn events(lua: &Lua, interrupt: InterruptHandle, origin: Instant) -> mlua::Result<Table> {
    let events = lua.create_table()?;
    events.raw_set(
        "arm",
        lua.create_function(
            |_, (owner, event, slot): (AnyUserData, AnyUserData, u64)| {
                let owner = owner.borrow::<ResourceOwner>()?;
                Ok(event.borrow::<Signal>()?.arm(owner.wake_queue(), slot))
            },
        )?,
    )?;
    events.raw_set(
        "disarm",
        lua.create_function(
            |_, (owner, event, slot): (AnyUserData, AnyUserData, u64)| {
                let owner = owner.borrow::<ResourceOwner>()?;
                event.borrow::<Signal>()?.disarm(owner.wake_queue(), slot);
                Ok(())
            },
        )?,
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
                wait(&interrupt, origin, deadline, Some(queue))?;
                queue.drain(&fired)
            },
        )?,
    )?;
    events.set_readonly(true);
    Ok(events)
}

/// Build the standard scope clock. Its waits run the thread's event loop, so
/// a sleeping scope still observes interruption, deadlines and provider I/O.
pub(crate) fn module(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let origin = Instant::now();
    let now_interrupt = interrupt.clone();
    let timed_interrupt = interrupt.clone();
    let clock = lua.create_table()?;
    clock.raw_set(
        "with_resources",
        lua.create_function(crate::task_resources::with_resources)?,
    )?;
    clock.raw_set(
        "with_timeout",
        lua.create_function(move |_, (seconds, callback): (Value, Function)| {
            let invalid = || Error::runtime("task timeout must be a finite, non-negative duration");
            let seconds = match seconds {
                Value::Integer(seconds) => seconds as f64,
                Value::Number(seconds) => seconds,
                _ => return Err(invalid()),
            };
            let duration = Duration::try_from_secs_f64(seconds).map_err(|_| invalid())?;
            let deadline = Instant::now().checked_add(duration).ok_or_else(invalid)?;
            timed_interrupt.run_until(deadline, || callback.call::<MultiValue>(()))
        })?,
    )?;
    clock.raw_set(
        "now",
        lua.create_function(move |_, ()| {
            now_interrupt.check()?;
            Ok(origin.elapsed().as_secs_f64())
        })?,
    )?;
    clock.raw_set("events", events(lua, interrupt.clone(), origin)?)?;
    clock.raw_set(
        "wait_until",
        lua.create_function(move |_, deadline: f64| wait(&interrupt, origin, Some(deadline), None))?,
    )?;
    clock.set_readonly(true);
    Ok(clock)
}
