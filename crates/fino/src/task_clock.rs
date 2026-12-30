use std::{
    thread,
    time::{Duration, Instant},
};

use mlua::{Error, Function, Lua, MultiValue, Table, Value};

use crate::{InterruptHandle, scoped_call};

const MAX_SLEEP: Duration = Duration::from_millis(10);

/// Build the standard scope clock. Sleep in bounded intervals so an idle
/// scheduler observes the same interruption as a running process or VM.
pub(crate) fn module(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let origin = Instant::now();
    let now_interrupt = interrupt.clone();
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
            timed_interrupt.run_until(deadline, || {
                scoped_call::call::<MultiValue>(lua, &callback, ())
            })
        })?,
    )?;
    clock.raw_set(
        "now",
        lua.create_function(move |_, ()| {
            now_interrupt.check()?;
            Ok(origin.elapsed().as_secs_f64())
        })?,
    )?;
    clock.raw_set(
        "wait_until",
        lua.create_function(move |_, deadline: f64| {
            if !deadline.is_finite() || deadline < 0.0 {
                return Err(Error::runtime(
                    "task clock deadline must be finite and non-negative",
                ));
            }
            loop {
                interrupt.check()?;
                let remaining = deadline - origin.elapsed().as_secs_f64();
                if remaining <= 0.0 {
                    return Ok(());
                }
                thread::sleep(InterruptHandle::bound_wait(Duration::from_secs_f64(
                    remaining.min(MAX_SLEEP.as_secs_f64()),
                )));
            }
        })?,
    )?;
    clock.set_readonly(true);
    Ok(clock)
}
