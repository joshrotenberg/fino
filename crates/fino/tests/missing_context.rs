use std::{
    fs,
    process::{Command, Output},
};

fn run(source: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.luau"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .arg("entry.luau")
        .output()
        .unwrap()
}

#[test]
fn a_call_without_the_context_names_the_function_at_the_callers_line() {
    for (call, expected) in [
        (
            r#"require("@fino/process").run({"git", "--version"})"#,
            "entry.luau:2: process.run: the first argument has no 'process'. Pass the script context (ctx). If you did, this host does not provide 'process'.",
        ),
        (
            r#"require("@fino/fs").read("notes.txt")"#,
            "entry.luau:2: fs.read: the first argument must be the script context (ctx), got string",
        ),
        (
            r#"require("@fino/task").scope(function() end)"#,
            "entry.luau:2: task.scope: the first argument must be the script context (ctx), got function",
        ),
        (
            r#"require("@fino/io").write_line()"#,
            "entry.luau:2: io.write_line: the first argument must be the script context (ctx), got nil",
        ),
        (
            r#"local ctx: any = ...; require("@fino/io").write_line({fs = ctx.fs}, "a")"#,
            "entry.luau:2: io.write_line: the first argument has no 'io'. Pass the script context (ctx). If you did, this host does not provide 'io'.",
        ),
        (
            r#"require("@fino/cli").parse({"--help"}, {name = "t"})"#,
            "entry.luau:2: cli.parse: the first argument has no 'env'. Pass the script context (ctx). If you did, this host does not provide 'env'.",
        ),
        (
            r#"local ctx: any = ...; for _ in require("@fino/fs").walk({fs = ctx.fs}, ".") do end"#,
            "entry.luau:2: fs.walk: the first argument has no 'path'. Pass the script context (ctx). If you did, this host does not provide 'path'.",
        ),
        (
            r#"local ctx = ...; require("@fino/task").scope(ctx, function(scope) require("@fino/http").request(scope, "http://127.0.0.1") end)"#,
            "entry.luau:2: http.request: the first argument must be the script context (ctx), got a task scope",
        ),
    ] {
        let output = run(&format!("-- fino: script\n{call}\n"));
        assert_eq!(output.status.code(), Some(1), "{call}: {output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(expected), "{call}: {error}");
    }
}

/// Calls every exported function of these modules, so a new wrapper in one of them
/// cannot leave the check out. Add a new module to the list.
const EVERY_FUNCTION: &str = r#"-- fino: script
local takes_no_context = {
    ["sqlite.integer"] = true, ["sqlite.records"] = true, ["sqlite.is_null"] = true,
    ["sqlite.text"] = true, ["sqlite.number"] = true, ["task.channel"] = true, ["task.current_scope"] = true,
}
local modules = {
    env = require("@fino/env"), fs = require("@fino/fs"), http = require("@fino/http"),
    io = require("@fino/io"), path = require("@fino/path"),
    process = require("@fino/process"), sqlite = require("@fino/sqlite"), sse = require("@fino/sse"),
    task = require("@fino/task"), tcp = require("@fino/tcp"),
}
local checked = 0
for name, module in modules do
    for key, member in module do
        local path = name .. "." .. key
        if type(member) == "function" and not takes_no_context[path] then
            local ok, failure = pcall(member, nil)
            local expected = path .. ": the first argument must be the script context (ctx), got nil"
            assert(not ok and string.find(failure, expected, 1, true), path .. " reported " .. tostring(failure))
            checked += 1
        end
    end
end
assert(checked >= 54, checked)
"#;

#[test]
fn every_context_function_reports_a_missing_context() {
    let output = run(EVERY_FUNCTION);
    assert!(output.status.success(), "{output:?}");
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_functions_report_a_missing_context() {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args([
            "--mcp",
            "-e",
            r#"for name, member in require("@fino/mcp") do
                local ok, failure = pcall(member, nil)
                assert(not ok and string.find(failure, "mcp." .. name .. ": the first argument must be the script context (ctx), got nil", 1, true), failure)
            end"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_host_that_leaves_out_an_optional_capability_keeps_its_own_message() {
    let output = run(r#"-- fino: script
local ok, failure = pcall(require("@fino/http").request, {}, nil, "http://127.0.0.1")
assert(not ok and string.find(failure, "host does not provide HTTP", 1, true), failure)
"#);
    assert!(output.status.success(), "{output:?}");
}

/// A context of the library without its `host` feature has such providers.
#[test]
fn a_provider_without_a_function_names_what_is_missing() {
    let output = run(r#"-- fino: script
local ctx: any = ...
local process, task = require("@fino/process"), require("@fino/task")
local watch = require("@fino/fs").watch
local limited: any = {process = {exit = ctx.process.exit}, fs = {read = ctx.fs.read}, task = ctx.task}
task.scope(limited, function(scope)
    for name, call in {
        ["process.run"] = function() process.run(limited, {"ls"}) end,
        ["process.shell"] = function() process.shell(limited, "ls") end,
        ["process.spawn"] = function() process.spawn(limited, scope, {"ls"}) end,
        ["process.spawn_shell"] = function() process.spawn_shell(limited, scope, "ls") end,
        ["process.pipeline"] = function() process.pipeline(limited, scope, {{"ls"}, {"wc"}}) end,
        ["fs.watch"] = function() watch(limited, scope, ".") end,
    } do
        local missing = ({
            ["process.shell"] = "process.run", ["process.spawn_shell"] = "process.spawn",
        } :: {[string]: string})[name] or name
        local ok, failure = pcall(call)
        assert(not ok and string.find(tostring(failure), "provider does not support " .. missing, 1, true),
            `{name} reported {failure}`)
    end
end)
"#);
    assert!(output.status.success(), "{output:?}");
}
