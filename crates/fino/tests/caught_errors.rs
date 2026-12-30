//! What a script sees when it prints a native error it caught, and what stays
//! the same: the error's type, and the report of an error nobody caught.
use std::{error::Error, process::Command};

use fino::{
    DeadlineExceeded, InlineLanguage, InterruptHandle, ProcessError,
    mlua::{Function, Lua, Value},
};

type TestResult = Result<(), Box<dyn Error>>;

/// The kind of the error that `process.run` raises for a program that does not exist.
const PROCESS_KIND: &str = if cfg!(unix) { "spawn" } else { "unsupported" };

fn eval(args: &[&str], source: &str) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .args(["-e", source])
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn a_caught_native_error_prints_as_its_message() {
    let (status, stdout, stderr) = eval(
        &[],
        r#"local ctx = ...
local json = require("@fino/json")
local task = require("@fino/task")
local toml = require("@fino/toml")
local function show(run)
    local ok, err = pcall(run)
    assert(not ok and typeof(err) == "error")
    print(err)
    assert(tostring(err) == `{err}` and tostring(err) == string.format("%*", err))
end
local marked = json.array()
marked[2] = "two"
show(function() json.decode("{") end)
show(function() json.encode(marked) end)
show(function() toml.decode("a = ") end)
show(function() task.with_timeout(ctx, 0, function() end) end)
show(function() ctx.process.run({"fino-no-such-program"}) end)
show(function() task.scope(ctx, function() error("in the body", 0) end) end)
show(function()
    task.scope(ctx, function(scope)
        scope.wait(0.001)
        error("after a wait", 0)
    end)
end)
show(function() (require :: any)("./fino-no-such-module") end)
print(select(2, pcall(error, "authored", 0)))"#,
    );
    assert_eq!(
        (status, stderr.as_str()),
        (Some(0), ""),
        "{stdout}\n{stderr}"
    );
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 9, "{stdout}");
    assert_eq!(
        lines[0],
        "json.decode: EOF while parsing an object at line 1 column 1"
    );
    assert_eq!(
        lines[1],
        "json.encode: expected a dense array without extra fields"
    );
    assert!(lines[2].starts_with("toml.decode: line 1"), "{stdout}");
    assert_eq!(lines[3], "evaluation deadline exceeded");
    assert!(
        lines[4].starts_with(&format!("ctx.process.run: {PROCESS_KIND}: ")),
        "{stdout}"
    );
    assert_eq!(lines[5..7], ["in the body", "after a wait"]);
    assert!(lines[7].contains("fino-no-such-module"), "{stdout}");
    assert_eq!(lines[8], "authored");
    assert!(!stdout.contains("runtime error:"), "{stdout}");
}

#[test]
fn an_uncaught_error_keeps_one_prefix_and_its_traceback() {
    let catch = "local json = require('@fino/json')\n\
                 local ok, err = pcall(json.decode, '{')\n";
    let message = "json.decode: EOF while parsing an object at line 1 column 1";
    for (last, first_line) in [
        ("json.decode('{')", format!("runtime error: {message}")),
        ("error(err, 0)", format!("runtime error: {message}")),
        (
            "error(`a.json: {err}`, 0)",
            format!("runtime error: a.json: {message}"),
        ),
    ] {
        let (status, stdout, stderr) = eval(&[], &format!("{catch}{last}"));
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{stderr}");
        assert_eq!(stderr.lines().next(), Some(first_line.as_str()), "{stderr}");
        assert_eq!(stderr.matches("runtime error:").count(), 1, "{stderr}");
        assert!(stderr.contains("\nstack traceback:\n\t"), "{stderr}");
    }
}

#[test]
fn an_uncaught_error_of_a_task_reports_the_frames_of_the_task() {
    let (status, stdout, stderr) = eval(
        &[],
        "local ctx = ...\n\
         require('@fino/task').scope(ctx, function()\n    error('broken')\nend)",
    );
    assert_eq!((status, stdout.as_str()), (Some(1), ""), "{stderr}");
    assert!(
        stderr.starts_with(
            "runtime error: <eval>.luau:3: broken\n\
             stack traceback:\n\
             \t<eval>.luau:3\n"
        ),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_scope_cleanup_failure_does_not_read_as_the_cause() {
    let (status, stdout, stderr) = eval(
        &[],
        r#"local ctx = ...
local fs = require("@fino/fs")
local path = ""
local ok, err = pcall(require("@fino/task").scope, ctx, function(scope)
    path = fs.temp_dir(ctx, scope)
    fs.rmdir(ctx, path)
    fs.write(ctx, path, "")
    error("primary", 0)
end)
fs.remove_file(ctx, path)
print(ok, err)"#,
    );
    assert_eq!((status, stderr.as_str()), (Some(0), ""), "{stdout}");
    assert!(
        stdout.starts_with("false\ttask scope cleanup failed (fs.temp_dir cleanup: ")
            && stdout.ends_with(") after this error: primary\n"),
        "{stdout}"
    );
}

#[test]
fn a_host_reads_the_typed_error_behind_the_short_text() -> TestResult {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    // Catch both errors, print them, and return the values that were caught.
    let caught: Function = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"local ctx = ...
local task = require("@fino/task")
local _, late = pcall(task.with_timeout, ctx, 0, function() end)
local _, missing = pcall(ctx.process.run, {"fino-no-such-program"})
return late, tostring(late), missing, tostring(missing)"#,
    )?;
    type Caught = (Value, String, Value, String);
    let run = || interrupt.run(|| caught.call::<Caught>(&ctx));

    let (_, late_text, _, _) = run()?;
    assert!(late_text.contains("\nstack traceback:\n"), "{late_text}");

    fino::shorten_caught_errors(&lua)?;
    let (late, late_text, missing, missing_text) = run()?;
    assert_eq!(late_text, "evaluation deadline exceeded");
    assert!(
        missing_text.starts_with(&format!("ctx.process.run: {PROCESS_KIND}: "))
            && !missing_text.contains('\n'),
        "{missing_text}"
    );
    let (Value::Error(late), Value::Error(missing)) = (late, missing) else {
        panic!("caught values are not native errors");
    };
    assert!(late.downcast_ref::<DeadlineExceeded>().is_some(), "{late}");
    assert_eq!(
        missing
            .downcast_ref::<ProcessError>()
            .map(|error| error.kind),
        Some(PROCESS_KIND)
    );
    // The host's own text of the same value keeps the traceback.
    assert!(late.to_string().contains("stack traceback:"), "{late}");

    // The type survives a rethrow through Luau and a native callback.
    let again: Function = lua.load("return function(err) error(err, 0) end").eval()?;
    let through = lua.create_function(move |_, err: Value| again.call::<()>(err))?;
    let error = through
        .call::<()>(Value::Error(late))
        .expect_err("the error was not raised again");
    assert!(
        error.downcast_ref::<DeadlineExceeded>().is_some(),
        "{error}"
    );
    Ok(())
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_failure_reads_the_kind_of_a_caught_deadline() {
    let (status, stdout, stderr) = eval(
        &["--mcp"],
        r#"local ctx = ...
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local task = require("@fino/task")
local _, late = pcall(task.with_timeout, ctx, 0, function() end)
local _, syntax = pcall(json.decode, "{")
local detail = mcp.failure(ctx, late)
print(detail and detail.kind, late)
print(mcp.failure(ctx, syntax), syntax)"#,
    );
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (
            Some(0),
            "deadline\tevaluation deadline exceeded\n\
             nil\tjson.decode: EOF while parsing an object at line 1 column 1\n",
            ""
        )
    );
}
