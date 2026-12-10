use std::{path::Path, sync::mpsc, thread, time::Duration};

use fino::{InterruptHandle, Interrupted};
use mlua::{Function, Lua, Table};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/embed-interrupt.luau");
const TIMEOUT: Duration = Duration::from_secs(5);

fn main() -> mlua::Result<()> {
    let count = cancel_and_resume()?;
    println!("Interrupted the first call. The same VM and table returned count={count}.");
    Ok(())
}

fn cancel_and_resume() -> mlua::Result<i64> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let update: Function = fino::load_module(&lua, Path::new(SCRIPT))?.raw_get("update")?;
    let state = lua.create_table_from([("count", 41)])?;

    // The only service is a line sink that lets the host observe entry into the slow call.
    let (started, began) = mpsc::channel();
    let (requested, acknowledged) = mpsc::channel();
    let output = lua.create_table()?;
    output.raw_set(
        "write-line",
        lua.create_function(move |_, line: String| {
            assert_eq!(line, "started");
            started.send(()).map_err(mlua::Error::external)?;
            // Return to Luau only after the host has requested cancellation.
            if !acknowledged
                .recv_timeout(TIMEOUT)
                .map_err(mlua::Error::external)?
            {
                return Err(mlua::Error::runtime("no active call to cancel"));
            }
            Ok(())
        })?,
    )?;
    let ctx = lua.create_table_from([("io", output)])?;

    let sender = interrupt.clone();
    let first = thread::scope(|scope| {
        let cancel = scope.spawn(move || {
            began.recv_timeout(TIMEOUT).map_err(std::io::Error::other)?;
            requested
                .send(sender.request())
                .map_err(std::io::Error::other)
        });
        let result = interrupt.run(|| update.call::<Table>((&ctx, &state, true)));
        cancel.join().expect("cancellation thread panicked")?;
        Ok::<_, mlua::Error>(result)
    })?;
    let error = first.expect_err("the slow call should be interrupted");
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(state.raw_get::<i64>("count")?, 41);

    let updated: Table = interrupt.run(|| update.call((&ctx, &state, false)))?;
    assert_eq!(updated.to_pointer(), state.to_pointer());
    updated.raw_get("count")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caller_can_cancel_and_reuse_its_vm() -> mlua::Result<()> {
        fino::check_file(Path::new(SCRIPT)).map_err(mlua::Error::runtime)?;
        assert_eq!(cancel_and_resume()?, 42);
        Ok(())
    }
}
