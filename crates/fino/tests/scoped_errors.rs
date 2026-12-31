//! An error value raised inside a callback that a native function runs.

use std::{fs, process::Command};

use fino::{
    InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table, Value},
};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

/// `raises(run)` calls `run(body)` with bodies that raise one value of each kind.
const HARNESS: &str = r#"
local ctx, path = ...
local function raises(name, run)
    local refusal = {code = "x"}
    for _, value in {refusal, 42, false, newproxy(), buffer.create(1), coroutine.create(print)} do
        local ran = false
        local ok, err = pcall(run, function() ran = true error(value, 0) end)
        assert(ran and not ok, name .. " did not raise")
        assert(rawequal(err, value), name .. " changed a " .. type(value) .. " to " .. type(err))
    end
    local ok, err = pcall(run, function() error(nil, 0) end)
    assert(not ok and err == nil, name .. " changed nil")
    -- A string keeps its message and gains the traceback, as before.
    local ok, err = pcall(run, function() error("text") end)
    assert(not ok and string.find(tostring(err), "text", 1, true), name .. " lost its text")
end
"#;

fn context(lua: &Lua) -> mlua::Result<Table> {
    let ctx = fino::standard_context(lua, InterruptHandle::default())?;
    ctx.raw_set("fs", fino::disk_filesystem(lua)?)?;
    #[cfg(feature = "sqlite")]
    fino::sqlite::install(lua, &ctx)?;
    Ok(ctx)
}

fn check(body: &str, path: Option<&str>) -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = context(&lua)?;
    let source = format!("{HARNESS}{body}");
    let main = fino::load_inline(&lua, fino::InlineLanguage::Luau, &source)?;
    main.call((ctx, path))
}

#[test]
fn task_callbacks_raise_the_original_value() -> mlua::Result<()> {
    check(
        r#"
local task = require("@fino/task")
raises("with_timeout", function(body) task.with_timeout(ctx, 60, body) end)
raises("scope", function(body) task.scope(ctx, body) end)
raises("scope task", function(body)
    task.scope(ctx, function(scope) scope.spawn(function() scope.wait(0) body() end) end)
end)
raises("scope timer", function(body)
    task.scope(ctx, function(scope)
        scope.spawn(function() scope.wait(60) end)
        scope.spawn(function() scope.wait(0.001) body() end)
    end)
end)
raises("scope in a task", function(body)
    task.scope(ctx, function(outer)
        outer.spawn(function() outer.wait(0) task.scope(ctx, body) end)
    end)
end)
raises("spawn", function(body) task.scope(ctx, function(scope) scope.spawn(body) end) end)
raises("nested", function(body)
    task.with_timeout(ctx, 60, function() task.scope(ctx, body) end)
end)
local a, b, c = task.with_timeout(ctx, 60, function() return 1, nil, 3 end)
assert(a == 1 and b == nil and c == 3)
"#,
        None,
    )
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_callbacks_raise_the_original_value_after_the_rollback()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("data.db");
    fino::sqlite::Connection::open(&path)?.execute_batch("CREATE TABLE data(i)")?;
    check(
        r#"
local sqlite = require("@fino/sqlite")
raises("with_open", function(body) sqlite.with_open(ctx, path, body) end)
raises("with_read_only", function(body) sqlite.with_read_only(ctx, path, body) end)
raises("with_snapshot", function(body) sqlite.with_snapshot(ctx, path, body) end)
if ctx.sqlite.with_owned_file then
    raises("with_owned_file", function(body)
        sqlite.with_owned_file(ctx, path, function() end, body)
    end)
    raises("with_owned_file validate", function(body)
        sqlite.with_owned_file(ctx, path, body, function() error("unexpected callback") end)
    end)
end
raises("nested transaction", function(body)
    sqlite.with_open(ctx, path, function(db) db:transaction(body) end)
end)
sqlite.with_open(ctx, path, function(db)
    raises("transaction", function(body)
        db:transaction(function(tx)
            tx:execute("INSERT INTO data VALUES(1)")
            body()
        end)
    end)
    assert(db:query("SELECT count(*) FROM data").rows[1][1] == 0, "rolled back")
    local a, b = db:transaction(function(tx)
        return tx:execute("INSERT INTO data VALUES(2)"), "kept"
    end)
    assert(a == 1 and b == "kept")

    -- A native error keeps its type, so a caller can still classify it.
    local ok, err = pcall(db.transaction, db, function(tx) tx:execute("nonsense") end)
    assert(not ok and typeof(err) == "error", typeof(err))
end)
"#,
        path.to_str(),
    )?;
    Ok(())
}

#[cfg(feature = "sqlite")]
#[test]
fn transaction_argument_errors_name_the_method_and_position() -> mlua::Result<()> {
    check(
        r#"
local sqlite = require("@fino/sqlite")
sqlite.with_open(ctx, ":memory:", function(db)
    local function message(...)
        local ok, err = pcall(db.transaction, ...)
        assert(not ok)
        return (string.split(tostring(err), "\n")[1])
    end
    local prefix = "bad argument `self` to `Database.transaction`: "
    assert(message() == prefix .. "error converting Lua missing argument to userdata")
    assert(message({}, print) == prefix
        .. "error converting Lua table to userdata (expected userdata of type 'Database')")
    assert(message(newproxy(), print) == prefix .. "userdata is not expected type", message(newproxy(), print))
    assert(message(db) == "bad argument #2 to `Database.transaction`: error converting Lua nil to function")
    assert(message(db, print, 5) == "bad argument #3 to `Database.transaction`: error converting Lua integer to table",
        message(db, print, 5))
    local nested = message(db, function() db:transaction(print) end)
    assert(nested == "runtime error: SQLite transactions cannot be nested on one connection. Use the argument of the db:transaction callback, such as tx in db:transaction(function(tx) ... end)", nested)
end)
"#,
        None,
    )
}

#[test]
fn an_interrupt_and_a_deadline_keep_their_types() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let run: Function = lua
        .load("local ctx, body = ...; ctx.task.with_timeout(60, function() ctx.task.with_resources(body) end)")
        .into_function()?;
    let stop = interrupt.clone();
    let request = lua.create_function(move |_, _: Value| {
        assert!(stop.request());
        stop.check()
    })?;
    let error = interrupt
        .run(|| run.call::<()>((&ctx, request)))
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");

    let expire: Function = lua
        .load(
            "local ctx = ...; ctx.task.with_timeout(0.01, function() ctx.task.wait_until(1e6) end)",
        )
        .into_function()?;
    let error = expire.call::<()>(ctx).unwrap_err();
    assert!(
        error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
        "{error}"
    );
    Ok(())
}

#[cfg(feature = "sqlite")]
#[test]
fn a_busy_callback_stops_for_a_deadline_and_a_request_and_rolls_back() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::sqlite::install(&lua, &ctx)?;
    let run: Function = lua
        .load(
            r#"
            local ctx, seconds, started = ...
            ctx.sqlite.with_open(":memory:", function(db)
                db:execute("CREATE TABLE data(i)")
                local ok, err = pcall(db.transaction, db, function(tx)
                    tx:execute("INSERT INTO data VALUES(1)")
                    ctx.task.with_timeout(seconds, function()
                        started()
                        while true do end
                    end)
                end)
                assert(not ok)
                assert(db:query("SELECT count(*) FROM data").rows[1][1] == 0, "rolled back")
                error(err)
            end)
            "#,
        )
        .into_function()?;
    let nothing = lua.create_function(|_, ()| Ok(()))?;
    let error = interrupt
        .run(|| fino::call::<()>(&lua, &run, (&ctx, 0.05, nothing)))
        .unwrap_err();
    assert!(
        error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
        "{error}"
    );

    let (started, start) = std::sync::mpsc::channel();
    let requester = interrupt.clone();
    let thread = std::thread::spawn(move || {
        start.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        requester.request()
    });
    let started =
        lua.create_function(move |_, ()| started.send(()).map_err(mlua::Error::external))?;
    let error = interrupt
        .run(|| fino::call::<()>(&lua, &run, (&ctx, 60, started)))
        .unwrap_err();
    assert!(thread.join().unwrap());
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    Ok(())
}

fn stderr(source: &str) -> std::io::Result<String> {
    let root = tempfile::tempdir()?;
    let script = root.path().join("main.luau");
    fs::write(&script, source)?;
    let output = Command::new(FINO).arg(&script).output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    // Luau shortens a long chunk name, so compare the parts after it.
    Ok(String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"))
}

#[test]
fn an_uncaught_value_keeps_the_traceback_of_the_line_that_raised_it() -> std::io::Result<()> {
    for raised in [
        "'refused'",
        "setmetatable({}, {__tostring = function() return 'refused' end})",
    ] {
        let error = stderr(&format!(
            "-- fino: script\n\
             local task = require('@fino/task')\n\
             local ctx = ...\n\
             local function refuse() error({raised}, 0) end\n\
             task.with_timeout(ctx, 60, function()\n\
             refuse()\n\
             end)\n"
        ))?;
        let lines: Vec<_> = error.lines().collect();
        assert_eq!(lines[0], "runtime error: refused", "{error}");
        assert_eq!(lines[1], "stack traceback:", "{error}");
        for (line, expected) in lines[2..].iter().zip([
            "\t[C]: in ?",
            "\t[C]: in function 'error'",
            "main.luau:4: in function 'refuse'",
            "main.luau:6: in function <",
            "\t[C]: in ?",
            "\t@fino/task.luau",
            "main.luau:5: in function <",
            "stack traceback:",
            "\t[C]: in ?",
            "\t@fino/task.luau",
            "main.luau:5: in function <",
        ]) {
            assert!(line.contains(expected), "{expected:?} in {line:?}\n{error}");
        }
    }
    Ok(())
}

#[test]
fn a_script_without_the_marker_reports_the_line_too() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let script = root.path().join("main.luau");
    fs::write(
        &script,
        "local task = require('@fino/task')
local ctx = ...
local function refuse()
    error(setmetatable({}, {__tostring = function() return 'refused' end}))
end
task.with_timeout(ctx, 60, refuse)
",
    )?;
    let mut runs = vec![Command::new(FINO)];
    runs[0].arg(&script);
    for flags in [&[][..], &["--bytecode"]] {
        let program = root.path().join(format!("program{}", runs.len()));
        let built = Command::new(FINO)
            .arg("build")
            .args(flags)
            .arg(&script)
            .arg("-o")
            .arg(&program)
            .output()?;
        assert!(built.status.success(), "{built:?}");
        runs.push(Command::new(program));
    }
    for mut run in runs {
        let output = run.output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.starts_with("runtime error: refused"), "{error}");
        assert!(
            error.contains("main.luau:4: in function 'refuse'"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn raising_a_caught_value_again_reports_both_places() -> std::io::Result<()> {
    let error = stderr(
        "-- fino: script\n\
         local task = require('@fino/task')\n\
         local ctx = ...\n\
         local ok, err = pcall(task.with_timeout, ctx, 60, function()\n\
         error({})\n\
         end)\n\
         error(err)\n",
    )?;
    let (latest, earlier) = error
        .split_once("earlier error with this value:")
        .expect(&error);
    assert!(latest.contains("main.luau:7: in function"), "{error}");
    assert!(earlier.contains("main.luau:5: in function"), "{error}");
    Ok(())
}

#[test]
fn raising_one_value_many_times_keeps_its_error_text_short() -> mlua::Result<()> {
    for body in [
        "task.scope(ctx, function() error(refused) end)",
        "task.scope(ctx, function() task.with_timeout(ctx, 60, function() error(refused) end) end)",
    ] {
        let text = |count: usize| -> mlua::Result<String> {
            let lua = Lua::new();
            let ctx = context(&lua)?;
            let source = format!(
                "local ctx, count = ...\n\
                 local task = require('@fino/task')\n\
                 local refused = table.freeze({{code = 'refused'}})\n\
                 for _ = 1, count do pcall(function() {body} end) end\n\
                 {body}"
            );
            let main = fino::load_inline(&lua, fino::InlineLanguage::Luau, &source)?;
            let error = fino::call::<()>(&lua, &main, (ctx, count)).unwrap_err();
            Ok(error.to_string())
        };
        let (few, many) = (text(2)?, text(200)?);
        assert_eq!(few.len(), many.len(), "{many}");
        assert_eq!(many.matches("earlier error").count(), 1, "{many}");
    }
    Ok(())
}

#[test]
fn a_panic_in_a_callback_reaches_the_host_as_a_panic() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = context(&lua)?;
    let boom = lua.create_function(|_, ()| -> mlua::Result<()> { panic!("host panic") })?;
    let run: Function = lua
        .load("local ctx, boom = ...; ctx.task.with_timeout(60, function() ctx.task.with_resources(function() boom() end) end)")
        .into_function()?;
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fino::call::<()>(&lua, &run, (&ctx, boom))
    }));
    let payload = caught.expect_err("the panic became an error");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"host panic"));
    // The VM and the next scoped call still work.
    let sum: i64 = fino::call(
        &lua,
        &lua.load("local ctx = ...; return ctx.task.with_timeout(60, function() return 1 + 1 end)")
            .into_function()?,
        &ctx,
    )?;
    assert_eq!(sum, 2);
    Ok(())
}

#[test]
fn a_value_with_a_failing_tostring_keeps_its_identity() -> mlua::Result<()> {
    check(
        r#"
local task = require("@fino/task")
for name, describe in {
    raises = function(value) return "code: " .. value.code end,
    yields = function() coroutine.yield() return "text" end,
    returns = function() return 5 end,
    nests = function() pcall(task.with_timeout, ctx, 60, function() error({}) end) return "ok" end,
} do
    local value = setmetatable({}, {__tostring = describe})
    local ok, err = pcall(task.with_timeout, ctx, 60, function() error(value) end)
    assert(not ok and rawequal(err, value), name .. " changed the value to " .. type(err))
end
"#,
        None,
    )
}

#[test]
fn nested_callbacks_use_no_more_c_calls_than_plain_ones() {
    // Luau stops at 200 nested C calls. A deadline takes one and a scope three.
    // An unoptimized build needs more stack here than a test thread has.
    let run = || {
        check(
            r#"
local task = require("@fino/task")
local function deadlines(count)
    if count == 0 then return 0 end
    return 1 + task.with_timeout(ctx, 60, function() return deadlines(count - 1) end)
end
assert(deadlines(190) == 190)
local function scopes(count)
    if count > 0 then task.scope(ctx, function() scopes(count - 1) end) end
end
scopes(60)
assert(not pcall(deadlines, 250))
assert(deadlines(190) == 190)
local results = table.pack(task.with_timeout(ctx, 60, function()
    return table.unpack(table.create(5000, "x"))
end))
assert(results.n == 5000 and results[5000] == "x")
"#,
            None,
        )
        .map_err(|error| error.to_string())
    };
    let thread = std::thread::Builder::new().stack_size(32 << 20);
    let result = thread.spawn(run).unwrap().join().unwrap();
    assert_eq!(result, Ok(()));
}

/// Run a chunk with `fino::call`, as a host runs a script.
fn uncaught(source: &str) -> mlua::Result<mlua::Error> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    #[cfg(feature = "sqlite")]
    fino::sqlite::install(&lua, &ctx)?;
    let main = lua.load(source).set_name("=main").into_function()?;
    // Without `InterruptHandle::run`, only the error can carry an exit.
    Ok(fino::call::<()>(&lua, &main, ctx).unwrap_err())
}

#[test]
fn a_host_gets_the_line_that_raised_an_uncaught_table() -> mlua::Result<()> {
    let error = uncaught(
        "local ctx = ...\n\
         local function deep() error({}) end\n\
         ctx.task.with_timeout(60, function()\n\
         deep()\n\
         end)\n",
    )?
    .to_string();
    for line in ["main:2: in function 'deep'", "main:4: in function"] {
        assert!(error.contains(line), "{line:?} in\n{error}");
    }
    Ok(())
}

#[test]
fn text_that_is_not_utf8_is_reported_with_replacement_characters() -> mlua::Result<()> {
    let error = uncaught(
        r#"error(setmetatable({}, {__tostring = function() return "caf\xe9 refused" end}))"#,
    )?
    .to_string();
    assert!(
        error.starts_with("runtime error: caf\u{fffd} refused\n"),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_deadline_that_expires_in_tostring_stays_a_deadline() -> mlua::Result<()> {
    let error = uncaught(
        "local ctx = ...\n\
         ctx.task.with_timeout(0.05, function()\n\
         ctx.task.with_resources(function()\n\
         error(setmetatable({}, {__tostring = function() while true do end end}))\n\
         end)\n\
         end)\n",
    )?;
    assert!(
        error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
        "{error}"
    );
    Ok(())
}

#[cfg(feature = "sqlite")]
#[test]
fn an_exit_passes_through_a_transaction_and_a_deadline_with_its_status() -> mlua::Result<()> {
    for body in [
        "ctx.sqlite.with_open(':memory:', function(db) db:transaction(function() leave() end) end)",
        "ctx.task.with_timeout(60, function() leave() end)",
        "ctx.sqlite.with_open(':memory:', function(db)\n\
         db:transaction(function() ctx.task.with_timeout(60, leave) end)\n\
         end)",
        "ctx.task.with_timeout(60, function()\n\
         ctx.sqlite.with_open(':memory:', function(db) db:transaction(leave) end)\n\
         end)",
    ] {
        let error = uncaught(&format!(
            "local ctx = ...\nlocal function leave() ctx.process.exit(7, 'stop') end\n{body}"
        ))?;
        let exit =
            fino::ScriptExit::from_error(&error).unwrap_or_else(|| panic!("{body}: {error}"));
        assert_eq!(exit.status(), 7, "{body}");
        assert_eq!(exit.message(), Some(&b"stop"[..]), "{body}");
    }
    Ok(())
}
