//! Release timing harness for #17. Use research/native-loop/bench.py.
use std::{
    env,
    path::Path,
    time::{Duration, Instant},
};

use fino::{
    Entry, InterruptHandle,
    mlua::{Lua, VmState, chunk::Compiler},
};

#[path = "../tests/fixtures/native_execution.rs"]
mod native_execution;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (args, deadline) = match args.as_slice() {
        [args @ .., mode] if mode == "deadline" => (args, true),
        args => (args, false),
    };
    let [file, jit, hook] = args else {
        return Err("usage: native_loop_probe FILE on|off none|noop|fino [deadline]".into());
    };
    if deadline && hook != "fino" {
        return Err("deadline requires the fino interrupt hook".into());
    }
    let lua = Lua::new();
    lua.enable_jit(match jit.as_str() {
        "on" => true,
        "off" => false,
        _ => return Err("expected on or off".into()),
    });
    lua.set_compiler(Compiler::new().set_type_info_level(1));
    let interrupt = InterruptHandle::default();
    match hook.as_str() {
        "none" => {}
        "noop" => lua.set_interrupt(|_| Ok(VmState::Continue)),
        "fino" => interrupt.install_vm_hook(&lua),
        _ => return Err("expected none, noop or fino".into()),
    }
    // SAFETY: the qualification callback uses the C ABI and pushes one boolean.
    let probe = unsafe { lua.create_c_function(native_execution::executing_native) }?;
    lua.globals().set("native_probe", probe)?;
    let Entry::Script(entry) = fino::load_entry(&lua, Path::new(file))? else {
        return Err("expected a Luau script".into());
    };
    let run = || entry.call::<()>(());
    if deadline {
        interrupt.run_until(Instant::now() + Duration::from_secs(30), run)?;
    } else {
        interrupt.run(run)?;
    }
    Ok(())
}
