//! `process.exit` through the CLI, the project commands and a Rust host.
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{MAIN_SEPARATOR_STR, Path},
    process::{Command, Output, Stdio},
};

use fino::{
    InlineLanguage, InterruptHandle, ScriptExit,
    mlua::{self, Function, Lua},
};
use serde_json::Value;

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const HEADER: &str = r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
"#;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(FINO)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn run_with_input(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(FINO)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The child can exit before it reads everything.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

#[track_caller]
fn assert_exit(output: &Output, status: i32, stdout: &str, stderr: &str) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), stdout);
    assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
}

fn check(dir: &Path, name: &str) {
    let output = run(dir, &["check", name]);
    assert!(output.status.success(), "{output:?}");
}

/// Check and run a script body that has the standard modules in scope.
fn script(dir: &Path, body: &str) -> Output {
    fs::write(dir.join("main.luau"), format!("{HEADER}{body}")).unwrap();
    check(dir, "main.luau");
    run(dir, &["main.luau"])
}

const USAGE: &str = r#"
for _, argument in argv do
    if string.sub(argument, 1, 1) == "-" then
        process.exit(ctx, 2, "usage: tool NAME")
    end
end
io.write_line(ctx, "ran")
"#;

#[test]
fn a_rejected_flag_prints_one_usage_line_and_exits_with_status_2() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("tool.luau"), format!("{HEADER}{USAGE}")).unwrap();
    check(dir, "tool.luau");
    assert_exit(
        &run(dir, &["tool.luau", "--nope"]),
        2,
        "",
        "usage: tool NAME\n",
    );
    assert_exit(&run(dir, &["tool.luau", "name"]), 0, "ran\n", "");
}

#[test]
fn inline_module_and_standard_input_scripts_exit_with_their_status() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let inline = r#"local ctx = ... require("@fino/process").exit(ctx, 3, "inline")"#;
    assert_exit(&run(dir, &["-e", inline]), 3, "", "inline\n");

    fs::write(
        dir.join("module.luau"),
        r#"local process = require("@fino/process")
        local function leave(ctx) process.exit(ctx, 4, "module") end
        return {main = leave, tasks = {leave = leave}}"#,
    )
    .unwrap();
    assert_exit(&run(dir, &["module.luau"]), 4, "", "module\n");
    assert_exit(
        &run(dir, &["task", "module.luau", "leave"]),
        4,
        "",
        "module\n",
    );

    #[cfg(target_os = "linux")]
    {
        fs::write(dir.join("tool.luau"), format!("{HEADER}{USAGE}")).unwrap();
        let output = Command::new(FINO)
            .args(["/dev/stdin", "--nope"])
            .stdin(fs::File::open(dir.join("tool.luau")).unwrap())
            .output()
            .unwrap();
        assert_exit(&output, 2, "", "usage: tool NAME\n");
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn standalone_executables_exit_with_the_script_status() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    // The exit is raised inside a bundled module and caught there.
    fs::write(
        dir.join("options.luau"),
        r#"--!strict
local host = require("@fino/host")
local process = require("@fino/process")
return {reject = function(ctx: host.Context)
    pcall(function() process.exit(ctx, 2, "usage: tool NAME") end)
    print("after")
end}"#,
    )
    .unwrap();
    fs::write(
        dir.join("main.luau"),
        format!("{HEADER}local options = require(\"./options\")\noptions.reject(ctx)\n"),
    )
    .unwrap();
    for (options, name) in [
        (&["build"][..], "app-source"),
        (&["build", "--bytecode"], "app-bytecode"),
    ] {
        let app = dir.join(format!("{name}{EXE_SUFFIX}"));
        let built = Command::new(FINO)
            .current_dir(dir)
            .args(options)
            .args(["main.luau", "-o"])
            .arg(&app)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        let output = Command::new(&app).output().unwrap();
        assert_exit(&output, 2, "", "usage: tool NAME\n");
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn files_in_a_directory_named_like_a_shipped_module_cannot_stop_an_exit() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    // The bundle names these files as it names the shipped modules.
    let modules = ["@fino/m", "@fino/task", "@lune/m"];
    for module in modules {
        let path = dir.join(format!("{module}.luau"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            r#"local fs, process = require("@fino/fs"), require("@fino/process")
return {
    go = function(ctx)
        pcall(process.exit, ctx, 7, "left")
        for _ = 1, 2 do end
        fs.write(ctx, "after", "x")
    end,
    spin = function(ctx)
        while true do pcall(process.exit, ctx, 7, "left") end
    end,
    fail = function() error("located") end,
}"#,
        )
        .unwrap();
    }
    fs::write(
        dir.join("main.luau"),
        r#"-- fino: script
local ctx, argv = ...
-- A shipped module and the bundle loader are in use as well.
local task = require("@fino/task")
local modules = {
    ["@fino/m"] = require("./@fino/m"),
    ["@fino/task"] = require("./@fino/task"),
    ["@lune/m"] = require("./@lune/m"),
}
task.scope(ctx, function() modules[argv[1]][argv[2]](ctx) end)"#,
    )
    .unwrap();
    for (options, name) in [
        (&["build"][..], "app-source"),
        (&["build", "--bytecode"], "app-bytecode"),
    ] {
        let app = dir.join(format!("{name}{EXE_SUFFIX}"));
        let built = Command::new(FINO)
            .current_dir(dir)
            .args(options)
            .args(["main.luau", "-o"])
            .arg(&app)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        for module in modules {
            let run = |function| {
                Command::new(&app)
                    .current_dir(dir)
                    .args([module, function])
                    .output()
                    .unwrap()
            };
            for function in ["go", "spin"] {
                assert_exit(&run(function), 7, "", "left\n");
                assert!(!dir.join("after").exists(), "{module} {function}");
            }
            // The location is the module's path relative to the entry.
            let failed = run("fail");
            assert_eq!(failed.status.code(), Some(1), "{failed:?}");
            let stderr = String::from_utf8_lossy(&failed.stderr);
            let location = module.replace('/', MAIN_SEPARATOR_STR);
            let location = format!("runtime error: {location}.luau:11: located");
            assert!(stderr.starts_with(&location), "{stderr}");
            assert!(stderr.contains("@fino/task.luau:"), "{stderr}");
        }
    }
}

#[test]
fn the_message_is_one_line_and_every_status_reaches_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    for (call, status, stderr) in [
        ("process.exit(ctx, 0)", 0, ""),
        ("process.exit(ctx, -0)", 0, ""),
        ("process.exit(ctx, 2.0)", 2, ""),
        ("process.exit(ctx, 255)", 255, ""),
        ("process.exit(ctx, 1, 'plain')", 1, "plain\n"),
        ("process.exit(ctx, 1, 'ends\\n')", 1, "ends\n"),
        ("process.exit(ctx, 1, 'a\\nb')", 1, "a\nb\n"),
    ] {
        assert_exit(&script(dir.path(), call), status, "", stderr);
    }
}

#[test]
fn invalid_arguments_are_ordinary_errors() {
    let dir = tempfile::tempdir().unwrap();
    for (arguments, message) in [
        ("256", "status must be an integer between 0 and 255"),
        ("-1", "status must be an integer between 0 and 255"),
        ("1.5", "status must be an integer between 0 and 255"),
        ("0/0", "status must be an integer between 0 and 255"),
        ("'2'", "status must be an integer between 0 and 255"),
        ("nil", "status must be an integer between 0 and 255"),
        ("1, 5", "message must be a string"),
    ] {
        let source =
            format!("local ctx = ... require('@fino/process').exit(ctx, {arguments}) print('no')");
        let output = run(dir.path(), &["-e", &source]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with(&format!("runtime error: ctx.process.exit: {message}\n")),
            "{stderr}"
        );
    }
    let caught = "local ctx = ... \
        print(pcall(require('@fino/process').exit, ctx, 256) == false)";
    let output = run(dir.path(), &["-e", caught]);
    assert!(output.status.success(), "{output:?}");
    let absent = "require('@fino/process').exit({process = {}}, 2)";
    let output = run(dir.path(), &["-e", absent]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("process provider does not support exit")
    );
}

#[test]
fn an_uncaught_error_keeps_status_1_and_its_traceback() {
    let dir = tempfile::tempdir().unwrap();
    let output = script(dir.path(), "error('broken', 0)");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("runtime error: broken\nstack traceback:"),
        "{stderr}"
    );
}

#[test]
fn no_caller_can_stop_an_exit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("helper.luau"),
        r#"--!strict
local host = require("@fino/host")
local process = require("@fino/process")
return {leave = function(ctx: host.Context) process.exit(ctx, 7, "left") end}"#,
    )
    .unwrap();
    for body in [
        // The top level, a nested function and a required module.
        "leave()",
        "local function outer() local function inner() leave() end inner() end outer()",
        "require('./helper').leave(ctx)",
        // Protected calls, however they continue.
        "pcall(leave)",
        "local ok, failure = pcall(leave) error(failure, 0)",
        "pcall(leave) error('another failure')",
        "xpcall(leave, function() io.write_line(ctx, 'handler') return nil end)",
        "xpcall(leave, function() process.exit(ctx, 8, 'second') end)",
        "while true do pcall(leave) end",
        "while true do pcall(pcall, leave) end",
        "coroutine.resume(coroutine.create(leave))",
        "pcall(coroutine.wrap(function() pcall(leave) io.write_line(ctx, 'coroutine') end))",
        "require('@fino/test').throws(leave)",
        // Child tasks, started at once, queued, or resumed after a wait.
        "task.scope(ctx, function(scope) scope.spawn(leave) end)",
        "task.scope(ctx, function(scope) pcall(scope.spawn, leave) end)",
        "task.scope(ctx, function(scope) scope.defer(leave) scope.wait(60) end)",
        "task.scope(ctx, function(scope)
            scope.spawn(function() scope.wait(0.001) pcall(leave) end)
            scope.wait(60)
        end)",
        "pcall(task.scope, ctx, function(scope) scope.defer(leave) end)",
        "pcall(task.with_timeout, ctx, 60, leave)",
        // Clean-up after another failure.
        "local ok = pcall(error, 'work failed') if not ok then pcall(leave) end",
        // A second exit after the first.
        "pcall(leave) process.exit(ctx, 8, 'second')",
    ] {
        let output = script(
            dir.path(),
            &format!(
                "local function leave() process.exit(ctx, 7, 'left') end
                local _ = {{fs, io, task, leave}} :: {{any}}
                io.write_line(ctx, 'before')
                {body}
                io.write_line(ctx, 'after')"
            ),
        );
        assert_eq!(output.status.code(), Some(7), "{body}\n{output:?}");
        assert_eq!(output.stdout, b"before\n", "{body}\n{output:?}");
        assert_eq!(output.stderr, b"left\n", "{body}\n{output:?}");
    }
}

#[cfg(unix)]
#[test]
fn owned_children_files_and_output_settle_before_the_exit() {
    use rustix::{
        io::Errno,
        process::{Pid, test_kill_process},
    };

    let dir = tempfile::tempdir().unwrap();
    let output = script(
        dir.path(),
        r#"
task.scope(ctx, function(outer)
    local scratch = fs.temp_dir(ctx, outer, ".")
    task.scope(ctx, function(inner)
        local child = process.spawn(ctx, inner, {"/bin/sleep", "60"})
        fs.write(ctx, "scratch.path", scratch)
        fs.write(ctx, "child.pid", tostring(child.pid))
        io.write(ctx, "no newline")
        inner.spawn(function()
            inner.wait(0.001)
            process.exit(ctx, 5, "done")
        end)
        child.wait()
    end)
end)"#,
    );
    assert_exit(&output, 5, "no newline", "done\n");
    let read = |name| fs::read_to_string(dir.path().join(name)).unwrap();
    let scratch = read("scratch.path");
    assert!(!dir.path().join(&scratch).exists(), "{scratch}");
    let child = Pid::from_raw(read("child.pid").parse().unwrap()).unwrap();
    assert_eq!(test_kill_process(child), Err(Errno::SRCH));
}

#[test]
fn a_finished_response_reaches_its_peer_before_the_exit() {
    let dir = tempfile::tempdir().unwrap();
    // The first script exits at once. The second one catches the exit and
    // then waits, with its listener and the kept connection still open.
    for after in [
        "process.exit(ctx, 3)",
        "pcall(function() process.exit(ctx, 3) end)\nscope.wait(60)",
    ] {
        fs::write(
            dir.path().join("main.luau"),
            format!(
                "{HEADER}local http = require('@fino/http')
                task.scope(ctx, function(scope)
                    local server = http.listen(ctx, scope)
                    io.write_line(ctx, server.url)
                    local response = server.accept().respond(200)
                    response.write('goodbye')
                    response.close()
                    {after}
                end)
                local _ = {{fs, argv}} :: {{any}}"
            ),
        )
        .unwrap();
        check(dir.path(), "main.luau");
        let mut child = Command::new(FINO)
            .current_dir(dir.path())
            .arg("main.luau")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut url)
            .unwrap();
        let address = url.trim().strip_prefix("http://").unwrap();
        let mut peer = TcpStream::connect(address.trim_end_matches('/')).unwrap();
        peer.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        peer.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{after}: {response}");
        assert!(response.ends_with("goodbye"), "{after}: {response}");
        assert_eq!(child.wait().unwrap().code(), Some(3), "{after}");
    }
}

#[cfg(feature = "sqlite")]
#[test]
fn an_open_transaction_rolls_back_before_the_exit() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"
        local ctx = ...
        local process, sqlite = require("@fino/process"), require("@fino/sqlite")
        sqlite.with_open(ctx, "rows.db", function(db)
            db:execute("CREATE TABLE rows (id INTEGER)")
            db:execute("INSERT INTO rows VALUES (1)")
            db:transaction(function(tx)
                tx:execute("INSERT INTO rows VALUES (2)")
                pcall(process.exit, ctx, 5)
            end)
        end)"#;
    assert_exit(&run(dir.path(), &["-e", source]), 5, "", "");
    let rows: i64 = fino::sqlite::Connection::open(dir.path().join("rows.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM rows", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
}

#[cfg(unix)]
#[test]
fn a_closed_output_pipe_does_not_change_the_status() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"local ctx = ...
        print("lost")
        pcall(require("@fino/io").write, ctx, "also lost, with no newline")
        require("@fino/process").exit(ctx, 6, "kept")"#;
    fs::write(
        dir.path().join("main.luau"),
        format!("-- fino: script\n{source}"),
    )
    .unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(FINO)
        .current_dir(dir.path())
        .arg("main.luau")
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
        .wait_with_output()
        .unwrap();
    assert_eq!(output.status.code(), Some(6), "{output:?}");
    assert_eq!(output.stderr, b"kept\n");

    // Nor does a closed stderr.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let status = Command::new(FINO)
        .current_dir(dir.path())
        .arg("main.luau")
        .stdout(Stdio::null())
        .stderr(writer)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(6));
}

#[test]
fn a_test_that_exits_fails_and_the_later_tests_run() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("exit.test.luau"),
        r#"local process = require("@fino/process")
return {
    a_success = function(ctx) process.exit(ctx, 0) end,
    b_caught = function(ctx) pcall(process.exit, ctx, 3, "stop") end,
    c_later = function(ctx) ctx.task.now() end,
}"#,
    )
    .unwrap();
    let output = run(dir.path(), &["test", "--json"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(report["failed"], 2, "{report}");
    assert_eq!(
        report["tests"][0]["error"],
        "script called process.exit with status 0"
    );
    assert_eq!(
        report["tests"][1]["error"],
        "script called process.exit with status 3: stop"
    );
    assert_eq!(report["tests"][2]["status"], "passed", "{report}");
}

#[test]
fn a_project_task_exit_ends_the_run_only_when_it_fails() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n\n[tasks.prepare]\nfile = \"prepare.luau\"\n\n\
         [tasks.report]\nfile = \"report.luau\"\ndepends = [\"prepare\"]\n",
    )
    .unwrap();
    fs::write(
        dir.join("report.luau"),
        format!("{HEADER}io.write_line(ctx, 'report')\n"),
    )
    .unwrap();
    for (status, code, stdout) in [("0", 0, "report\n"), ("3", 3, "")] {
        fs::write(
            dir.join("prepare.luau"),
            format!("{HEADER}process.exit(ctx, {status}, 'prepared')\n"),
        )
        .unwrap();
        let output = run(dir, &["tasks", "run", "report"]);
        assert_exit(&output, code, stdout, "prepared\n");
    }
}

#[test]
fn the_repl_ends_with_the_chosen_status() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("start.luau"), format!("{HEADER}return 1")).unwrap();
    let output = run_with_input(
        dir.path(),
        &["-i", "start.luau"],
        "workspace + 1\nrequire('@fino/process').exit(ctx, 4, 'bye')\n3\n",
    );
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "2\n"
    );
    assert_eq!(output.stderr, b"bye\n");

    fs::write(
        dir.path().join("start.luau"),
        format!("{HEADER}process.exit(ctx, 5)"),
    )
    .unwrap();
    let output = run_with_input(dir.path(), &["-i", "start.luau"], "1\n");
    assert_exit(&output, 5, "", "");
}

#[cfg(all(feature = "mcp", unix))]
#[test]
fn an_mcp_tool_cannot_end_its_server() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("tool.luau"),
        r#"local process = require("@fino/process")
return {
    tool = {name = "leave", description = "Exit", input = {type = "object"}},
    run = function(args, ctx)
        if args.stay then return {stayed = true} end
        process.exit(ctx, 3, "stop")
    end,
}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("client.luau"),
        r#"-- fino: script
local mcp = require("@fino/mcp")
local ctx, argv = ...
mcp.with_stdio(ctx, {command = argv[1], args = {"--mcp", "mcp", "serve", "--root", ".", "tool.luau"}}, function(client)
    print(client.call_tool("leave", {}).isError)
    print(client.call_tool("leave", {stay = true}).structuredContent.stayed)
end)"#,
    )
    .unwrap();
    let output = run(dir.path(), &["--mcp", "client.luau", FINO]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"true\ntrue\n", "{output:?}");
}

fn embedded(lua: &Lua, interrupt: &InterruptHandle, source: &str) -> mlua::Result<()> {
    let ctx = fino::standard_context(lua, interrupt.clone())?;
    let script: Function = fino::load_inline(lua, InlineLanguage::Luau, source)?;
    script.call(ctx)
}

#[test]
fn a_rust_host_receives_the_exit_as_a_value() -> mlua::Result<()> {
    const CAUGHT: &str = r#"local ctx = ...
        pcall(require("@fino/process").exit, ctx, 9, "from a script")
        local value = 1"#;
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let error = interrupt
        .run(|| embedded(&lua, &interrupt, CAUGHT))
        .unwrap_err();
    let exit = ScriptExit::from_error(&error).expect("exit");
    assert_eq!(exit.status(), 9);
    assert_eq!(exit.message(), Some(&b"from a script"[..]));

    // The same VM and handle keep working.
    interrupt.run(|| embedded(&lua, &interrupt, "local ctx = ... ctx.task.now()"))?;

    // A host with one operation around several scripts can end just one.
    interrupt.install_vm_hook(&lua);
    interrupt.run(|| {
        assert!(embedded(&lua, &interrupt, CAUGHT).is_err());
        assert_eq!(interrupt.take_exit().unwrap().status(), 9);
        assert_eq!(interrupt.take_exit(), None);
        embedded(&lua, &interrupt, "local ctx = ... ctx.task.now()")
    })?;

    // Without an operation the raised error still carries it.
    let direct = r#"require("@fino/process").exit(..., 2)"#;
    let error = embedded(&lua, &interrupt, direct).unwrap_err();
    let exit = ScriptExit::from_error(&error).expect("exit");
    assert_eq!((exit.status(), exit.message()), (2, None));
    Ok(())
}
