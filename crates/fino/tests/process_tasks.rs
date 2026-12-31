#![cfg(any(target_os = "macos", target_os = "linux"))]
//! `process.run` and `process.shell` in a task let the other tasks run.
//! Everywhere else they hold up the script. Both ways have the same results.
//! `process_cleanup.rs` tests what is left when a call or Fino is stopped.

use std::{cell::RefCell, rc::Rc};

use fino::{InlineLanguage, InterruptHandle, ProcessError, load_inline, standard_context};
use mlua::{Function, Lua, Table, Value};

/// Run `source` with the names that the cases use.
fn evaluate(lua: &Lua, ctx: &Table, source: &str) -> mlua::Result<()> {
    let source = format!(
        "local ctx, extra = ...\n\
         local process = require(\"@fino/process\")\n\
         local task = require(\"@fino/task\")\n{source}"
    );
    load_inline(lua, InlineLanguage::Luau, &source)?
        .call((ctx, lua.globals().get::<Value>("extra")?))
}

fn passes(source: &str) -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    evaluate(&lua, &ctx, source)
}

/// `events` has the names in the order in which they were noted.
const NOTED: &str = r#"
local events: {string} = {}
local function note(name: string) table.insert(events, name) end
local function noted(expected: string)
    local seen = table.concat(events, " ")
    assert(seen == expected, `{seen} instead of {expected}`)
end
"#;

#[test]
fn a_timer_fires_while_a_task_runs_a_command() -> mlua::Result<()> {
    for call in [
        r#"process.shell(ctx, "sleep 1")"#,
        r#"process.run(ctx, {"sleep", "1"})"#,
    ] {
        passes(&format!(
            r#"{NOTED}
task.scope(ctx, function(scope)
    scope.spawn(function() scope.wait(0.1) note("timer") end)
    assert({call}.success)
    note("command")
end)
noted("timer command")"#
        ))?;
    }
    Ok(())
}

#[test]
fn commands_in_two_tasks_run_at_the_same_time() -> mlua::Result<()> {
    let root = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    lua.globals().set("extra", root.path().to_str().unwrap())?;
    // Each command ends only when the other has started.
    evaluate(
        &lua,
        &ctx,
        r#"
local source = ': > "$1"; until test -e "$2"; do sleep 0.02; done; echo "$1"'
local outputs: {string} = {}
task.scope(ctx, function(scope)
    for index, names in {{"a", "b"}, {"b", "a"}} do
        scope.spawn(function()
            local result = process.shell(ctx, source, names, {cwd = extra, timeout = 20})
            outputs[index] = assert(result.stdout)
        end)
    end
end)
assert(outputs[1] == "a\n" and outputs[2] == "b\n")"#,
    )
}

#[test]
fn a_hundred_commands_run_at_the_same_time() -> mlua::Result<()> {
    passes(
        r#"
local ended = 0
local started = ctx.task.now()
task.scope(ctx, function(scope)
    for index = 1, 100 do
        scope.spawn(function()
            local result = process.shell(ctx, 'sleep 1; echo "$1"', {tostring(index)})
            assert(result.stdout == `{index}\n`)
            ended += 1
        end)
    end
end)
assert(ended == 100)
-- One after another, they take 100 seconds.
assert(ctx.task.now() - started < 30, `took {ctx.task.now() - started} s`)"#,
    )
}

/// What a call gave, in a form that two ways to call can be compared by.
fn describe(result: Value) -> mlua::Result<String> {
    match result {
        Value::Table(result) => {
            let mut fields = Vec::new();
            for pair in result.pairs::<String, Value>() {
                let (name, value) = pair?;
                fields.push(match value {
                    Value::String(text) if text.as_bytes().len() > 100 => {
                        format!("{name}: {} bytes", text.as_bytes().len())
                    }
                    Value::String(text) => format!("{name}: {:?}", text.to_string_lossy()),
                    value => format!("{name}: {value:?}"),
                });
            }
            fields.sort();
            Ok(fields.join(", "))
        }
        Value::Error(error) => Ok(match error.downcast_ref::<ProcessError>() {
            Some(failure) => {
                let partial = failure.partial_output().map(|(stdout, stderr)| {
                    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
                    (text(stdout), text(stderr))
                });
                format!(
                    "{failure} | {} {:?} {partial:?}",
                    failure.kind, failure.os_code
                )
            }
            // The rest is a stack trace.
            None => error.to_string().lines().next().unwrap().to_owned(),
        }),
        other => panic!("unexpected result {other:?}"),
    }
}

/// Calls, and a part of what they give.
const CASES: &[(&str, &str)] = &[
    (
        r#"process.shell(ctx, "echo out; echo err >&2; exit 7")"#,
        "status: Integer(7)",
    ),
    (
        r#"process.shell(ctx, "kill -KILL $$")"#,
        "signal: Integer(9)",
    ),
    (
        r#"process.shell(ctx, "exit 3", nil, {stdout = "inherit"})"#,
        "status: Integer(3)",
    ),
    // The output ends long before the program does.
    (
        r#"process.shell(ctx, "echo first; exec >&- 2>&-; sleep 0.6; exit 4")"#,
        "status: Integer(4)",
    ),
    (
        r#"process.shell(ctx, "exec >&- 2>&-; sleep 20", nil, {timeout = 0.5})"#,
        "exceeded 0.5 s",
    ),
    (
        r#"process.run(ctx, {"cat"}, {input = "some input"})"#,
        "stdin_complete: Boolean(true)",
    ),
    // A program that does not read all of its input.
    (
        r#"{complete = process.shell(ctx, "exec <&-; sleep 0.2", nil, {input = string.rep("i", 1000000)}).stdin_complete}"#,
        "complete: Boolean(false)",
    ),
    (
        r#"process.run(ctx, {"cat"}, {input = string.rep("i", 16 * 1024 * 1024), max_output = 16 * 1024 * 1024})"#,
        "stdout: 16777216 bytes",
    ),
    (
        r#"process.shell(ctx, "echo out; echo err >&2; sleep 20", nil, {timeout = 0.7})"#,
        r#"ctx.process.run: timeout: exceeded 0.7 s deadline | timeout None Some(("out\n", "err\n"))"#,
    ),
    // `grace` gives the program time to write more.
    (
        r#"process.shell(ctx, "exec 2>/dev/null; trap 'echo bye; exit 0' TERM; echo out; while :; do sleep 0.05; done", nil, {timeout = 0.7, grace = 20})"#,
        r#"exceeded 0.7 s deadline | timeout None Some(("out\nbye\n", ""))"#,
    ),
    (
        r#"process.run(ctx, {"yes"}, {max_output = 6})"#,
        "ctx.process.run: output-limit: combined output exceeded max_output | output-limit None Some((\"y\\ny\\ny\\n\"",
    ),
    // `on_limit` returns that output instead.
    (
        r#"process.shell(ctx, "echo out; echo err >&2; sleep 20", nil, {timeout = 0.7, on_limit = "return"})"#,
        "signal: Integer(9), status: Integer(137), stderr: \"err\\n\", stdin_bytes: Integer(0), stdin_complete: Boolean(true), stdout: \"out\\n\", stopped_by: \"timeout\", success: Boolean(false)",
    ),
    (
        r#"process.run(ctx, {"yes"}, {max_output = 6, on_limit = "return"})"#,
        "stdout: \"y\\ny\\ny\\n\", stopped_by: \"max_output\", success: Boolean(false)",
    ),
    // The program ends by itself with status 0 in its grace period.
    (
        r#"process.shell(ctx, "exec 2>/dev/null; trap 'echo bye; exit 0' TERM; echo out; while :; do sleep 0.05; done", nil, {timeout = 0.7, grace = 20, on_limit = "return"})"#,
        "status: Integer(0), stderr: \"\", stdin_bytes: Integer(0), stdin_complete: Boolean(true), stdout: \"out\\nbye\\n\", stopped_by: \"timeout\", success: Boolean(false)",
    ),
    // The option changes neither a result within the limits nor other errors.
    (
        r#"process.shell(ctx, "printf 123456; exit 3", nil, {timeout = 20, max_output = 6, on_limit = "return"})"#,
        "status: Integer(3), stderr: \"\", stdin_bytes: Integer(0), stdin_complete: Boolean(true), stdout: \"123456\", success: Boolean(false)",
    ),
    (
        r#"process.shell(ctx, "echo out; sleep 20 &", nil, {on_limit = "return"})"#,
        "ctx.process.run: pipe-open-after-exit: ",
    ),
    (
        r#"process.run(ctx, {"no-such-program"}, {on_limit = "return"})"#,
        "ctx.process.run: spawn: ",
    ),
    (
        r#"process.run(ctx, {"true"}, {on_limit = "keep"} :: any)"#,
        "ctx.process.run: on_limit must be raise or return",
    ),
    (
        r#"process.shell(ctx, "printf 12345; printf 6 >&2", nil, {max_output = 6})"#,
        "status: Integer(0)",
    ),
    (
        r#"process.shell(ctx, "echo out; sleep 20 &")"#,
        "ctx.process.run: pipe-open-after-exit: output pipes stayed open after direct-child exit | pipe-open-after-exit None Some((\"out\\n\"",
    ),
    (
        r#"process.run(ctx, {"no-such-program"})"#,
        "ctx.process.run: spawn: \"no-such-program\": No such file or directory (os error 2) | spawn Some(2) None",
    ),
    (
        r#"process.run(ctx, {"true"}, {cwd = "/no-such-directory"})"#,
        "spawn: cwd \"no-such-directory\": ",
    ),
    (
        r#"process.run(ctx, {} :: {string})"#,
        "ctx.process.run: argv must be dense with a nonempty executable",
    ),
    (
        r#"process.run(ctx, {"true"}, {timeout = 0})"#,
        "ctx.process.run: timeout must be a finite number",
    ),
    (
        r#"process.run(ctx, {"true"}, {no_such_option = 1} :: any)"#,
        "ctx.process.run: unknown option no_such_option",
    ),
];

#[test]
fn a_task_gets_the_results_and_errors_of_a_blocking_call() -> mlua::Result<()> {
    for (call, expected) in CASES {
        let lua = Lua::new();
        let ctx = standard_context(&lua, InterruptHandle::default())?;
        let seen = Rc::new(RefCell::new(Vec::new()));
        let results = seen.clone();
        let record: Function = lua.create_function(move |_, result: Value| {
            results.borrow_mut().push(describe(result)?);
            Ok(())
        })?;
        lua.globals().set("extra", record)?;
        evaluate(
            &lua,
            &ctx,
            &format!(
                r#"
local function call() return {call} end
local record: any = extra
record(select(2, pcall(call)))
local others = 0
task.scope(ctx, function(scope)
    local ticks = scope.spawn(function()
        while true do scope.wait(0.01) others += 1 end
    end)
    record(select(2, pcall(call)))
    ticks.cancel()
end)"#
            ),
        )?;
        let seen = seen.borrow();
        assert!(seen[0].contains(expected), "{call}: {}", seen[0]);
        // How much of an endless output was read is not defined.
        assert_eq!(seen[0], seen[1], "{call}");
    }
    Ok(())
}

#[test]
fn a_call_that_cannot_wait_in_its_scope_holds_up_the_other_tasks() -> mlua::Result<()> {
    for call in [
        "task.with_timeout(ctx, 60, run)",
        "coroutine.wrap(run)()",
        // The scope lets no task wait any more.
        "scope.cancel() run()",
    ] {
        passes(&format!(
            r#"{NOTED}
task.scope(ctx, function(scope)
    scope.spawn(function() scope.wait(0.05) note("timer") end)
    local function run()
        assert(process.shell(ctx, "sleep 0.5; echo out").stdout == "out\n")
        note("command")
    end
    {call}
end)
if events[2] == nil then note("timer") end
noted("command timer")"#
        ))?;
    }
    Ok(())
}

#[test]
fn a_program_that_ended_in_time_succeeds_when_its_task_runs_late() -> mlua::Result<()> {
    // The other task holds the thread until both limits have long passed. The
    // output takes several reads and still fits in a pipe.
    passes(
        r#"
task.scope(ctx, function(scope)
    scope.spawn(function()
        local result = process.shell(ctx, "sleep 0.1; head -c 40000 /dev/zero", nil, {timeout = 0.6})
        assert(result.success and #assert(result.stdout) == 40000)
    end)
    for _ = 1, 3 do
        local started = ctx.task.now()
        while ctx.task.now() - started < 0.4 do end
        scope.wait(0)
    end
end)"#,
    )
}

#[test]
fn a_host_that_supplies_its_own_run_keeps_it_in_a_task() -> mlua::Result<()> {
    let lua = Lua::new();
    for rest in [false, true] {
        let ctx = standard_context(&lua, InterruptHandle::default())?;
        // Either `run` alone, or `run` in place of the standard one.
        let provider = if rest {
            ctx.raw_get::<Table>("process")?
        } else {
            lua.create_table()?
        };
        provider.raw_set(
            "run",
            lua.create_function(|lua, argv: Table| {
                let result = lua.create_table()?;
                result.raw_set("stdout", format!("host {}", argv.get::<String>(1)?))?;
                Ok(result)
            })?,
        )?;
        ctx.raw_set("process", provider)?;
        evaluate(
            &lua,
            &ctx,
            r#"
assert(process.run(ctx, {"echo"}).stdout == "host echo")
task.scope(ctx, function()
    assert(process.run(ctx, {"echo"}).stdout == "host echo")
    assert(process.shell(ctx, "exit 1").stdout == "host /bin/sh")
end)"#,
        )?;
    }
    Ok(())
}

#[test]
fn a_cancelled_task_leaves_the_others_and_their_commands_alone() -> mlua::Result<()> {
    let root = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    lua.globals().set("extra", root.path().to_str().unwrap())?;
    evaluate(
        &lua,
        &ctx,
        &format!(
            r#"{NOTED}
local loop = "; while :; do sleep 0.05; done"
local started = ctx.task.now()
task.scope(ctx, function(scope)
    local function start(source: string, options: process.RunOptions?): task.Handle
        return scope.spawn(function()
            process.shell(ctx, source .. loop, nil, options)
            note("unreachable")
        end)
    end
    local plain = start("true")
    -- It cleans up in its grace period, while the scope is still open.
    local polite = start("trap 'echo bye > bye; exit' TERM", {{grace = 30, cwd = extra}})
    -- It uses its whole grace period, and the others go on.
    local stubborn = start("trap '' TERM", {{grace = 2}})
    scope.spawn(function()
        assert(process.shell(ctx, "until test -s bye; do sleep 0.05; done; cat bye", nil, {{cwd = extra, timeout = 20}}).stdout == "bye\n")
        note("command")
    end)
    scope.wait(0.5)
    for _, handle in {{plain, polite, stubborn}} do
        assert(handle.cancel() and not handle.cancel())
    end
    note("cancelled")
    scope.wait(0)
    note("timer")
end)
note("ended")
noted("cancelled timer command ended")
local seconds = ctx.task.now() - started
assert(seconds >= 2.4 and seconds < 25, `the scope took {{seconds}} s`)"#
        ),
    )
}

/// The task sleeps until the program does something.
#[cfg(target_os = "linux")]
#[test]
fn a_waiting_task_does_not_poll_its_command() -> mlua::Result<()> {
    passes(
        r#"
local polls = 0
local standard: any = ctx.process
local provider = table.clone(standard)
function provider.begin_run(...)
    local running = standard.begin_run(...)
    return {
        ready = running.ready,
        cancel = running.cancel,
        poll = function()
            polls += 1
            return running.poll()
        end,
    }
end
local counted: any = {process = provider}
task.scope(ctx, function()
    assert(process.shell(counted, "echo out; exec >&- 2>&-; sleep 1", nil, {timeout = 60}).stdout == "out\n")
end)
assert(polls >= 2 and polls < 10, `{polls} polls`)"#,
    )
}
