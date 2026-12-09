use std::{
    thread,
    time::{Duration, Instant},
};

use mlua::{Error, Lua, Table};

use crate::InterruptHandle;

const MAX_SLEEP: Duration = Duration::from_millis(10);

/// Build the standard scope clock. Sleep in bounded intervals so an idle
/// scheduler observes the same interruption as a running process or VM.
pub(crate) fn module(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let origin = Instant::now();
    let now_interrupt = interrupt.clone();
    let clock = lua.create_table()?;
    clock.raw_set(
        "with_resources",
        lua.create_function(crate::task_resources::with_resources)?,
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
                thread::sleep(Duration::from_secs_f64(
                    remaining.min(MAX_SLEEP.as_secs_f64()),
                ));
            }
        })?,
    )?;
    clock.set_readonly(true);
    Ok(clock)
}
