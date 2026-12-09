#![cfg(unix)]

use std::{
    cell::Cell,
    io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, ProcessError,
    mlua::{self, Function, Lua, Table},
};
use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/process-pipeline.luau")
}

fn parse_pids(line: &str) -> [Pid; 2] {
    let live = line.strip_prefix("live ").unwrap();
    let (first, second) = live.split_once(' ').unwrap();
    [first, second].map(|part| Pid::from_raw(part.parse().unwrap()).unwrap())
}

fn assert_reaped(pids: [Pid; 2]) {
    for pid in pids {
        assert_eq!(test_kill_process(pid), Err(Errno::SRCH), "{pid:?}");
    }
}

#[test]
fn checked_cli_pipeline_streams_binary_data_and_times_out() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let path = fixture();
    let checked = Command::new(cli).arg("check").arg(&path).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(path).output()?;
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("binary pipeline completed"));
    parse_pids(lines.next().unwrap());
    assert_eq!(lines.next(), Some("pipeline timeout settled"));
    assert_eq!(lines.next(), Some("follow-up pipeline completed"));
    assert_eq!(lines.next(), None);
    Ok(())
}

#[test]
fn embedded_pipeline_reaps_both_stages_before_reusing_the_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let live = Rc::new(Cell::new(None::<[Pid; 2]>));
    let settled = Rc::new(Cell::new(false));
    let seen = live.clone();
    let closed = settled.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            if line.starts_with("live ") {
                let pids = parse_pids(&line);
                for pid in pids {
                    assert_eq!(test_kill_process(pid), Ok(()));
                }
                seen.set(Some(pids));
            } else if line == "pipeline timeout settled" {
                assert_reaped(seen.get().expect("expected live pipeline PIDs"));
                closed.set(true);
            } else if line == "follow-up pipeline completed" {
                assert!(closed.get());
            }
            Ok(())
        })?,
    )?;
    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a pipeline fixture script");
    };
    script.call::<()>((ctx, lua.create_table()?))?;
    assert!(settled.get());
    assert_reaped(live.get().unwrap());
    Ok(())
}

#[test]
fn pipeline_rejects_invalid_stages_and_recovers_from_a_partial_launch() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let marker = temp.path().join("unexpected");
    let missing = temp.path().join("no-executable");
    let sleeper = temp.path().join("pipeline-rollback-stage");
    symlink("/bin/sleep", &sleeper)?;
    let first_command = format!("{} 30", sleeper.display());
    let runner_pid = std::process::id().to_string();
    let inspect = lua.create_function(move |_, expected: bool| {
        let snapshot = Command::new("ps")
            .args(["-ww", "-e", "-o", "ppid=", "-o", "args="])
            .output()?;
        assert!(snapshot.status.success(), "{snapshot:?}");
        let running = String::from_utf8_lossy(&snapshot.stdout)
            .lines()
            .any(|line| {
                line.trim_start()
                    .split_once(char::is_whitespace)
                    .is_some_and(|(parent, args)| {
                        parent == runner_pid && args.trim() == first_command
                    })
            });
        assert_eq!(running, expected, "pipeline stage visibility after launch");
        Ok(())
    })?;
    let fixture: Table = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, marker, missing, sleeper, inspect = ...
local run = {"/bin/sh", "-c", [=[printf unexpected > "$1"]=], "stage", marker}
return {
    invalid = function()
        return task.scope(ctx, function(scope)
            for _, stages in {{}, {[1] = run, [3] = run}, {run, {}}, {run, {"/bin/cat", false}}, {run, extra = run}} do
                local ok, err = pcall(process.pipeline, ctx, scope, stages)
                assert(not ok and string.find(tostring(err), "ctx.process.pipeline", 1, true))
            end
        end)
    end,
    observe = function()
        return task.scope(ctx, function(scope)
            process.pipeline(ctx, scope, {{sleeper, "30"}})
            inspect(true)
            assert(scope.cancel())
        end)
    end,
    partial = function()
        return task.scope(ctx, function(scope)
            local ok, failure = pcall(process.pipeline, ctx, scope, {{sleeper, "30"}, {missing}})
            assert(not ok)
            inspect(false)
            error(failure, 0)
        end)
    end,
    next = function()
        return task.scope(ctx, function(scope)
            local pipeline = process.pipeline(ctx, scope, {{"/usr/bin/true"}})
            assert(pipeline.wait()[1].success)
        end)
    end,
}
"#,
    )?
    .call((
        ctx,
        marker.to_str().unwrap(),
        missing.to_str().unwrap(),
        sleeper.to_str().unwrap(),
        inspect,
    ))?;
    let invalid = fixture.raw_get::<Function>("invalid")?;
    assert_eq!(invalid.call::<String>(())?, "completed");
    assert!(!marker.exists());
    assert_eq!(
        fixture.raw_get::<Function>("observe")?.call::<String>(())?,
        "cancelled"
    );

    let partial = fixture.raw_get::<Function>("partial")?;
    let error = partial.call::<String>(()).unwrap_err();
    assert_eq!(error.downcast_ref::<ProcessError>().unwrap().kind, "spawn");
    assert!(error.to_string().contains("pipeline stage 2"), "{error}");
    assert_eq!(
        fixture.raw_get::<Function>("next")?.call::<String>(())?,
        "completed"
    );
    Ok(())
}

#[test]
fn an_early_consumer_closes_the_upstream_pipe() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local upstream, downstream
local result = task.scope(ctx, function(scope)
    local timer = scope.delay(5, function() error("producer did not exit after the pipe closed") end)
    local pipeline = process.pipeline(ctx, scope, {
        {"/usr/bin/yes"},
        {"/usr/bin/head", "-c", "1"},
    })
    pipeline.close_stdin()
    assert(pipeline.read_stdout(1) == "y")
    assert(pipeline.read_stdout(1) == nil)
    local stages = pipeline.wait()
    upstream, downstream = stages[1].signal, stages[2].success
    assert(timer.cancel())
end)
return result, upstream, downstream
"#,
    )?;
    let (status, upstream, downstream): (String, i32, bool) = script.call(ctx)?;
    assert_eq!(status, "completed");
    assert_eq!(upstream, rustix::process::Signal::PIPE.as_raw());
    assert!(downstream);
    Ok(())
}
