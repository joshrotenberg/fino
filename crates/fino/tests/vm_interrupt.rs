//! Interrupts and deadlines reach Luau that is busy in native code, protected
//! by `pcall` or waiting in a provider, while the VM's interrupt callback
//! stays unset until one of them is due.
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use fino::{
    DeadlineExceeded, InterruptHandle, Interrupted, ScriptExit,
    mlua::{self, Function, Lua, chunk::Compiler, ffi},
};

#[path = "fixtures/native_execution.rs"]
mod native_execution;

// The directive compiles every function of the chunk natively, including a
// caller that the compiler inlines `spin` into.
const SPIN: &str = r#"--!native
local probe, entered = native_probe, entered
local function spin(stage: number)
    entered(stage, probe())
    local total = 0
    while true do
        total += 1
    end
end
"#;

struct Host {
    lua: Lua,
    interrupt: InterruptHandle,
    entered: mpsc::Receiver<(u32, bool)>,
}

fn host() -> mlua::Result<Host> {
    let lua = Lua::new();
    lua.set_compiler(Compiler::new().set_type_info_level(1));
    // SAFETY: the helper uses the C calling convention and pushes one Boolean.
    let probe = unsafe { lua.create_c_function(native_execution::executing_native) }?;
    lua.globals().raw_set("native_probe", probe)?;
    let (sender, entered) = mpsc::channel();
    lua.globals().raw_set(
        "entered",
        lua.create_function(move |_, stage: (u32, bool)| {
            sender.send(stage).map_err(mlua::Error::external)
        })?,
    )?;
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    Ok(Host {
        lua,
        interrupt,
        entered,
    })
}

fn callback_is_set(lua: &Lua) -> bool {
    let mut set = false;
    // SAFETY: the closure reads one field of the VM's callback table.
    unsafe {
        lua.exec_raw::<()>((), |state| {
            set = (*ffi::lua_callbacks(state)).interrupt.is_some();
        })
    }
    .unwrap();
    set
}

fn native_codegen() -> bool {
    // SAFETY: this query needs no VM pointer and has no side effects.
    unsafe { ffi::luau_codegen_supported() != 0 }
}

/// Request an interrupt shortly after each stage reports that it is spinning.
fn interrupt_stages(
    interrupt: &InterruptHandle,
    entered: mpsc::Receiver<(u32, bool)>,
    stages: u32,
) -> thread::JoinHandle<Vec<(u32, bool)>> {
    let requester = interrupt.clone();
    thread::spawn(move || {
        (0..stages)
            .map(|_| {
                let stage = entered.recv_timeout(Duration::from_secs(10)).unwrap();
                // Let the evaluator enter the loop after the callback returns.
                thread::sleep(Duration::from_millis(5));
                assert!(requester.request(), "no active operation at {stage:?}");
                stage
            })
            .collect()
    })
}

#[test]
fn an_interrupt_lands_in_a_native_loop_and_leaves_the_callback_unset() -> mlua::Result<()> {
    let Host {
        lua,
        interrupt,
        entered,
    } = host()?;
    assert!(!callback_is_set(&lua), "an idle hook must cost nothing");
    let spin: Function = lua.load(format!("{SPIN} return spin")).eval()?;
    let controller = interrupt_stages(&interrupt, entered, 1);
    let started = Instant::now();
    let error = interrupt.run(|| spin.call::<()>(7)).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(controller.join().unwrap(), [(7, native_codegen())]);
    assert_eq!(interrupt.run(|| lua.load("return 7").eval::<i64>())?, 7);
    assert!(!callback_is_set(&lua), "delivery must clear the callback");
    Ok(())
}

#[test]
fn a_swallowed_interrupt_is_delivered_again_by_the_next_request() -> mlua::Result<()> {
    let Host {
        lua,
        interrupt,
        entered,
    } = host()?;
    let swallow: Function = lua
        .load(format!(
            r#"{SPIN}
return function()
    local caught = 0
    while caught < 2 do
        if not pcall(spin, caught) then
            caught += 1
        end
    end
    spin(caught)
end"#
        ))
        .eval()?;
    let controller = interrupt_stages(&interrupt, entered, 3);
    let error = interrupt.run(|| swallow.call::<()>(())).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let stages = controller.join().unwrap();
    // Both protected calls enter `spin` natively. Luau finishes the caller in
    // the interpreter once it has caught an error, so the last loop runs there.
    let native = native_codegen();
    assert_eq!(stages[..2], [(0, native), (1, native)]);
    assert_eq!(stages[2].0, 2);
    Ok(())
}

/// Run the function that `source` returns. It gets `leave`, which exits with
/// status 7, and `reached`.
fn exit_status(host: &Host, source: &str) -> mlua::Result<(u8, Vec<String>)> {
    let ctx = fino::standard_context(&host.lua, host.interrupt.clone())?;
    let exit: Function = ctx.get::<mlua::Table>("process")?.get("exit")?;
    let leave = host
        .lua
        .load("local exit = ... return function() exit(7) end")
        .call::<Function>(exit)?;
    let reached = Rc::new(RefCell::new(Vec::new()));
    let record = reached.clone();
    let reached_now = host.lua.create_function(move |_, step: String| {
        record.borrow_mut().push(step);
        Ok(())
    })?;
    let script: Function = host.lua.load(source).eval()?;
    let started = Instant::now();
    let error = host
        .interrupt
        .run(|| script.call::<()>((leave, reached_now)))
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5));
    let status = ScriptExit::from_error(&error).expect("exit").status();
    // The callback goes away again once no exit is recorded.
    host.interrupt
        .run(|| host.lua.load("return 7").eval::<i64>())?;
    assert!(!callback_is_set(&host.lua));
    let reached = reached.borrow().clone();
    Ok((status, reached))
}

#[test]
fn a_swallowed_exit_is_raised_again_in_native_and_interpreted_loops() -> mlua::Result<()> {
    let host = host()?;
    // Swallow an ordinary error first and report how the function goes on.
    // Luau looks up a global in the interpreter here and stays there, so the
    // native case uses locals only.
    for (swallow, native) in [
        ("resume(create(failing))", native_codegen()),
        ("pcall(failing)", false),
    ] {
        let source = format!(
            r#"--!native
            local probe, resume, create = native_probe, coroutine.resume, coroutine.create
            local function failing() error("ordinary") end
            return function(leave, reached)
                local failing = failing
                {swallow}
                reached(if probe() then "native" else "interpreted")
                failing = leave
                {swallow}
                local total = 0
                while true do total += 1 end
            end"#
        );
        let (status, reached) = exit_status(&host, &source)?;
        assert_eq!(status, 7);
        let expected = if native { "native" } else { "interpreted" };
        assert_eq!(reached, [expected], "{swallow}");
    }
    Ok(())
}

#[test]
fn an_exit_is_raised_again_each_time_it_is_swallowed() -> mlua::Result<()> {
    let host = host()?;
    let source = r#"
        return function(leave, reached)
        local function inner()
            pcall(leave)
            reached("after the first")
        end
        local function outer()
            pcall(inner)
            reached("after the second")
        end
        pcall(outer)
        reached("after the third")
        end"#;
    let (status, reached) = exit_status(&host, source)?;
    assert_eq!(status, 7);
    assert!(reached.is_empty(), "{reached:?}");
    Ok(())
}

#[test]
fn an_exit_recorded_before_the_vm_is_connected_is_still_raised() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let exit: Function = ctx.get::<mlua::Table>("process")?.get("exit")?;
    let error = interrupt
        .run(|| {
            assert!(exit.call::<()>(7).is_err());
            interrupt.install_vm_hook(&lua);
            assert!(lua.load("while true do end").exec().is_err());
            Ok(())
        })
        .unwrap_err();
    assert_eq!(ScriptExit::from_error(&error).expect("exit").status(), 7);
    Ok(())
}

#[test]
fn a_deadline_lands_in_busy_native_code_and_again_after_it_is_caught() -> mlua::Result<()> {
    let Host {
        lua,
        interrupt,
        entered,
    } = host()?;
    let caught = Rc::new(RefCell::new(Vec::new()));
    let record = caught.clone();
    lua.globals().raw_set(
        "caught_now",
        lua.create_function(move |_, ()| {
            record.borrow_mut().push(Instant::now());
            Ok(())
        })?,
    )?;
    lua.globals().raw_set(
        "callback_is_set",
        lua.create_function(|lua, ()| Ok(callback_is_set(lua)))?,
    )?;
    let busy: Function = lua
        .load(format!(
            r#"{SPIN}
local caught_now, callback_is_set = caught_now, callback_is_set
return function()
    assert(not callback_is_set(), "a pending deadline must cost nothing")
    for stage = 1, 2 do
        assert(not pcall(spin, stage))
        caught_now()
    end
    return "returned after the deadline"
end"#
        ))
        .eval()?;
    let limit = Duration::from_millis(60);
    let native = native_codegen();
    let expected = [(1, native), (2, native)];
    let mut attempts = 0;
    let deadline = loop {
        attempts += 1;
        caught.borrow_mut().clear();
        let deadline = Instant::now() + limit;
        let error = interrupt
            .run_until(deadline, || busy.call::<String>(()))
            .unwrap_err();
        assert!(
            error.downcast_ref::<DeadlineExceeded>().is_some(),
            "{error}"
        );
        assert!(Instant::now() >= deadline, "delivered before the deadline");
        let stages: Vec<_> = entered.try_iter().collect();
        if stages == expected && caught.borrow().len() == 2 {
            break deadline;
        }
        // A busy machine can pause this thread outside `spin`. The next error
        // then arrives there, before the stage or its catch is recorded. Try
        // again.
        assert!(
            stages.iter().all(|stage| expected.contains(stage)),
            "{stages:?}"
        );
        assert!(attempts < 20, "never reached both stages: {stages:?}");
        assert_eq!(interrupt.run(|| lua.load("return 7").eval::<i64>())?, 7);
    };
    let caught = caught.borrow();
    assert_eq!(caught.len(), 2);
    assert!(caught[0] >= deadline, "delivered before the deadline");
    let late = caught[0] - deadline;
    assert!(
        late < Duration::from_secs(2),
        "first delivery {late:?} late"
    );
    // A caught expiry is raised again once Luau has had time to unwind.
    // Measure the least time from the deadline: this thread can be paused
    // between the first error and its record in `caught`.
    let earliest = deadline + Duration::from_millis(25);
    assert!(caught[1] >= earliest, "redelivered too soon");
    let again = caught[1] - caught[0];
    assert!(again < Duration::from_secs(2), "redelivered {again:?}");
    assert_eq!(interrupt.run(|| lua.load("return 7").eval::<i64>())?, 7);
    assert!(!callback_is_set(&lua));
    Ok(())
}

#[test]
fn an_interrupt_ends_an_idle_wait() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let wait: Function = lua
        .load("local ctx = ... ctx.task.wait_until(ctx.task.now() + 30)")
        .into_function()?;
    let requester = interrupt.clone();
    let controller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        let requested = Instant::now();
        while !requester.request() {
            assert!(requested.elapsed() < Duration::from_secs(10));
            thread::yield_now();
        }
        requested
    });
    let error = interrupt.run(|| wait.call::<()>(ctx)).unwrap_err();
    let stopped = Instant::now();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let waited = stopped - controller.join().unwrap();
    assert!(waited < Duration::from_secs(5), "idle wait took {waited:?}");
    Ok(())
}

#[test]
fn a_replaced_or_closed_vm_is_no_longer_woken() -> mlua::Result<()> {
    let first = Lua::new();
    let second = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&first);
    interrupt.install_vm_hook(&second);
    // The host takes the first VM's interrupt back for its own use.
    first.remove_interrupt();
    drop(second);
    interrupt
        .run(|| {
            assert!(interrupt.request());
            Ok(())
        })
        .unwrap_err();
    assert!(!callback_is_set(&first));
    assert_eq!(first.load("return 7").eval::<i64>()?, 7);
    Ok(())
}

#[test]
fn a_handle_is_disconnected_while_requests_keep_coming() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let other = InterruptHandle::default();
    let count = lua
        .load("local n = 0 for i = 1, 200 do n += i end return n")
        .into_function()?;
    let stop = Arc::new(AtomicBool::new(false));
    let requester = thread::spawn({
        let (interrupt, stop) = (interrupt.clone(), stop.clone());
        move || {
            while !stop.load(Ordering::Relaxed) {
                interrupt.request();
            }
        }
    });
    let error = interrupt
        .run(|| {
            for _ in 0..20_000 {
                interrupt.install_vm_hook(&lua);
                // Only the handle that connected the VM disconnects it.
                other.remove_vm_hook(&lua);
                interrupt.remove_vm_hook(&lua);
                assert!(!callback_is_set(&lua));
                // The request is still pending, and nothing delivers it here.
                assert_eq!(count.call::<f64>(())?, 20_100.0);
                assert!(!callback_is_set(&lua));
            }
            Ok(())
        })
        .unwrap_err();
    stop.store(true, Ordering::Relaxed);
    requester.join().unwrap();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    // A host callback set afterwards is left alone.
    lua.set_interrupt(|_| Ok(mlua::VmState::Continue));
    interrupt.remove_vm_hook(&lua);
    assert!(callback_is_set(&lua));
    Ok(())
}

#[test]
fn requests_race_with_vms_that_open_and_close() -> mlua::Result<()> {
    let interrupt = InterruptHandle::default();
    let stop = Arc::new(AtomicBool::new(false));
    let requesters: Vec<_> = (0..2)
        .map(|_| {
            let (interrupt, stop) = (interrupt.clone(), stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    interrupt.request();
                    thread::yield_now();
                }
            })
        })
        .collect();
    let mut interrupted = 0;
    for _ in 0..500 {
        let lua = Lua::new();
        interrupt.install_vm_hook(&lua);
        // A deadline keeps the timer waking this VM as well.
        let sum = interrupt.run_until(Instant::now() + Duration::from_millis(1), || {
            lua.load("local n = 0 for i = 1, 20000 do n += i end return n")
                .eval::<f64>()
        });
        match sum {
            Ok(sum) => assert_eq!(sum, 200_010_000.0),
            Err(error) if error.downcast_ref::<Interrupted>().is_some() => interrupted += 1,
            Err(error) => assert!(
                error.downcast_ref::<DeadlineExceeded>().is_some(),
                "{error}"
            ),
        }
    }
    stop.store(true, Ordering::Relaxed);
    for requester in requesters {
        requester.join().unwrap();
    }
    assert!(interrupted > 0, "no request reached a running VM");
    Ok(())
}

#[cfg(unix)]
mod cli {
    use std::{
        fs,
        io::{self, BufRead, BufReader},
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    use rustix::process::{Pid, Signal, kill_process};

    fn start(source: &str) -> io::Result<(tempfile::TempDir, Child)> {
        let temp = tempfile::tempdir()?;
        let script = temp.path().join("busy.luau");
        fs::write(&script, source)?;
        let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut ready = String::new();
        BufReader::new(cli.stdout.take().unwrap()).read_line(&mut ready)?;
        assert_eq!(ready, "ready\n");
        Ok((temp, cli))
    }

    fn exit_within(cli: &mut Child, limit: Duration) -> io::Result<Option<i32>> {
        let start = Instant::now();
        loop {
            if let Some(status) = cli.try_wait()? {
                return Ok(status.code());
            }
            if start.elapsed() > limit {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn interrupted(mut cli: Child) -> io::Result<()> {
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        let status = exit_within(&mut cli, Duration::from_secs(10))?;
        let _ = cli.kill();
        let output = cli.wait_with_output()?;
        assert_eq!(status, Some(130), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("evaluation interrupted"),
            "{output:?}"
        );
        Ok(())
    }

    #[test]
    fn sigint_stops_native_and_interpreted_loops() -> io::Result<()> {
        for source in [
            "--!native\nlocal function spin() local n = 0 while true do n += 1 end end\nprint('ready')\nspin()",
            "local function step(n) return n + 1 end\nprint('ready')\nlocal n = 0\nwhile true do n = step(n) end",
            "print('ready')\nwhile true do end",
        ] {
            let (_temp, cli) = start(source)?;
            interrupted(cli)?;
        }
        Ok(())
    }

    #[test]
    fn a_second_sigint_stops_a_loop_that_swallowed_the_first() -> io::Result<()> {
        let (_temp, mut cli) = start(
            "local function spin() while true do end end\nprint('ready')\npcall(spin)\nspin()",
        )?;
        // Let the script enter the protected loop before the first signal.
        thread::sleep(Duration::from_millis(100));
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        // The script catches this interrupt and spins again.
        assert_eq!(exit_within(&mut cli, Duration::from_millis(300))?, None);
        interrupted(cli)
    }
}

/// With the callback installed all the time, mlua 0.12.3 raised the running
/// frame's stack limit a little at each host error the frame caught. A loop
/// stopped with "stack overflow" after about 45,000 of them.
#[test]
fn a_loop_keeps_catching_host_errors() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("catching.luau"),
        r#"local json = require("@fino/json")
local base64 = require("@fino/base64")
local function catch(count: number, fail: (string) -> unknown, input: string)
    for index = 1, count do
        local ok, message = pcall(fail, input)
        local text = tostring(message)
        assert(not ok and not string.find(text, "stack overflow", 1, true), `{index}: {text}`)
    end
end
catch(100000, json.decode, "[1,")
catch(20000, base64.decode, "!!!")
print("caught")
"#,
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .arg("catching.luau")
        .output()
        .unwrap();
    assert_eq!(
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).trim_end(),
            String::from_utf8_lossy(&output.stderr).as_ref(),
        ),
        (Some(0), "caught", "")
    );
}
