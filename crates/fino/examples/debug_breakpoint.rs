//! Pause the original reference-project entry inside Fino's Luau VM.

use std::{cell::Cell, ffi::CStr, path::Path, rc::Rc, sync::Arc};

use fino::{
    Entry, InterruptHandle,
    mlua::{self, Function, IntoLuaMulti, Lua, LuaString, Thread, chunk::Compiler, ffi},
};

const BREAKPOINT: i32 = 5;
const BREAKPOINT_CHUNK: &str = "example:debug-breakpoint-chunk";

#[derive(Clone, Copy)]
struct Stop {
    line: i32,
    breaks: Option<f64>,
}

thread_local! {
    // The example owns a single VM on this thread. Leave mlua's callback
    // userdata alone.
    static STOP: Cell<Option<Stop>> = const { Cell::new(None) };
}

unsafe extern "C-unwind" fn pause_at_breakpoint(
    state: *mut ffi::lua_State,
    frame: *mut ffi::lua_Debug,
) {
    // SAFETY: Luau calls this hook with the active thread. Only a yieldable
    // thread can break without raising an error across a C call. Luau gives
    // the hook space on the stack, and we pop each local we read.
    unsafe {
        if ffi::lua_isyieldable(state) == 0 {
            return;
        }
        let mut breaks = None;
        for index in 1.. {
            let name = ffi::lua_getlocal(state, 0, index);
            if name.is_null() {
                break;
            }
            let found = CStr::from_ptr(name) == c"breaks";
            if found && ffi::lua_type(state, -1) == ffi::LUA_TNUMBER {
                breaks = Some(ffi::lua_tonumber(state, -1));
            }
            ffi::lua_pop(state, 1);
            if found {
                break;
            }
        }
        // The saved program counter backs up once the hook returns, so use
        // the hook's line and local scope for the stop snapshot.
        let line = (*frame).currentline;
        if STOP
            .try_with(|slot| slot.set(Some(Stop { line, breaks })))
            .is_ok()
        {
            ffi::lua_break(state);
        }
    }
}

fn set_breakpoint(lua: &Lua, function: &Function, enabled: bool) -> mlua::Result<i32> {
    if function.info().what == "C" {
        return Err(mlua::Error::runtime("breakpoints require a Luau function"));
    }
    // SAFETY: This example owns the VM and its debug hook. The stack argument
    // is a checked Luau function. The protected call replaces it with the
    // installed line. No raw state or Rust-owned values escape the call.
    unsafe {
        lua.exec_raw(function.clone(), |state| {
            let line = ffi::lua_breakpoint(state, 1, BREAKPOINT, i32::from(enabled));
            (*ffi::lua_callbacks(state)).debugbreak = enabled.then_some(pause_at_breakpoint);
            ffi::lua_pop(state, 1);
            ffi::lua_pushinteger(state, line.into());
        })
    }
}

fn resume(lua: &Lua, thread: &Thread, args: impl IntoLuaMulti) -> mlua::Result<i32> {
    // SAFETY: exec_raw holds the VM lock. Index 1 roots a coroutine from this
    // VM. The following stack slots are the arguments, which can be moved to
    // that coroutine after checking capacity. The caller validates the status.
    unsafe {
        lua.exec_raw((thread.clone(), args), |state| {
            let coroutine = ffi::lua_tothread(state, 1);
            let nargs = ffi::lua_gettop(state) - 1;
            let status = if ffi::lua_checkstack(coroutine, nargs) != 0 {
                ffi::lua_xmove(state, coroutine, nargs);
                ffi::lua_resume_(coroutine, state, nargs)
            } else {
                ffi::LUA_ERRMEM
            };
            ffi::lua_settop(state, 0);
            ffi::lua_pushinteger(state, status.into());
        })
    }
}

fn stopped_source(lua: &Lua, thread: &Thread) -> mlua::Result<LuaString> {
    // SAFETY: The owned coroutine is paused at a Luau breakpoint. Copy the
    // frame's source string onto the host stack while the coroutine is rooted.
    unsafe {
        lua.exec_raw(thread.clone(), |state| {
            let coroutine = ffi::lua_tothread(state, 1);
            let mut frame: ffi::lua_Debug = std::mem::zeroed();
            let has_frame = ffi::lua_getinfo(coroutine, 0, c"s".as_ptr(), &mut frame) != 0;
            if has_frame && !frame.source.is_null() {
                ffi::lua_pushstring(state, frame.source);
            } else {
                ffi::lua_pushstring(state, c"".as_ptr());
            }
            // The coroutine used as the first argument isn't a return value.
            ffi::lua_remove(state, 1);
        })
    }
}

fn main() -> mlua::Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/reference-project");
    std::env::set_current_dir(&project)?;
    let lua = Lua::new();
    lua.enable_jit(false);
    lua.set_compiler(Compiler::new().set_type_info_level(1).set_debug_level(2));

    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    let output = fino::standard_output(&lua)?;
    let write_line: Function = output.raw_get("write_line")?;
    let writes = Rc::new(Cell::new(0));
    let writes_seen = writes.clone();
    output.raw_set(
        "write_line",
        lua.create_function(move |_, text: LuaString| {
            if text.as_bytes().as_ref() != b"sample.txt: 2 lines" {
                return Err(mlua::Error::runtime("unexpected line-count report"));
            }
            write_line.call::<()>(text)?;
            writes_seen.set(writes_seen.get() + 1);
            Ok(())
        })?,
    )?;
    ctx.raw_set("io", output)?;
    let argv = lua.create_table()?;

    let module = project.join("src/lines.luau").canonicalize()?;
    let target_file = module.clone();
    fino::set_file_chunk_hook(
        &lua,
        Some(Arc::new(move |lua, path, chunk| {
            if path == target_file {
                let installed = set_breakpoint(lua, chunk, true)?;
                if installed != BREAKPOINT {
                    return Err(mlua::Error::runtime(format!(
                        "expected breakpoint at line {BREAKPOINT}, installed at line {installed}",
                    )));
                }
                lua.set_named_registry_value(BREAKPOINT_CHUNK, chunk.clone())?;
                eprintln!("Installed pending breakpoint while loading src/lines.luau:{installed}");
            }
            Ok(())
        })),
    )?;
    let Entry::Script(entry) = fino::load_entry(&lua, Path::new("main.luau"))? else {
        return Err(mlua::Error::runtime(
            "expected the reference project script",
        ));
    };
    let target = lua.create_thread(entry.clone())?;

    interrupt.run(|| {
        assert!(
            lua.named_registry_value::<Option<Function>>(BREAKPOINT_CHUNK)?
                .is_none(),
            "the module must stay unloaded until the entry runs",
        );
        assert_eq!(
            resume(&lua, &target, (&ctx, &argv))?,
            ffi::LUA_BREAK,
            "the original Fino entry must suspend at the breakpoint",
        );
        assert_eq!(writes.get(), 0);

        let source = stopped_source(&lua, &target)?;
        let Stop { line, breaks } = STOP
            .take()
            .ok_or_else(|| mlua::Error::runtime("missing breakpoint snapshot"))?;
        assert_eq!(source.to_str()?.strip_prefix('@'), module.to_str());
        assert_eq!(line, BREAKPOINT);
        assert_eq!(breaks, Some(2.0));
        eprintln!("Stopped at src/lines.luau:{line}, breaks = 2");

        let chunk: Function = lua.named_registry_value(BREAKPOINT_CHUNK)?;
        assert_eq!(set_breakpoint(&lua, &chunk, false)?, BREAKPOINT);
        fino::set_file_chunk_hook(&lua, None)?;
        lua.unset_named_registry_value(BREAKPOINT_CHUNK)?;
        assert_eq!(
            resume(&lua, &target, ())?,
            ffi::LUA_OK,
            "the original Fino entry must finish after resume",
        );
        assert_eq!(writes.get(), 1);
        eprintln!("Resumed the original Fino entry to completion");

        entry.call::<()>((&ctx, &argv))?;
        assert_eq!(writes.get(), 2);
        eprintln!("Ran the entry again in the same VM after removing the breakpoint");
        Ok(())
    })
}
