use std::{fs, process::Command};

use serde_json::Value;

/// Check one file and return its error messages with their line and column.
fn errors(source: &str) -> Vec<(u64, u64, String)> {
    errors_with_modules(source, &[])
}

fn errors_with_modules(source: &str, modules: &[(&str, &str)]) -> Vec<(u64, u64, String)> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.luau"), source).unwrap();
    for (path, module) in modules {
        fs::write(dir.path().join(path), module).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .args(["check", "--json", "entry.luau"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["severity"] == "error")
        .map(|diagnostic| {
            assert_eq!(diagnostic["code"], "TypeError", "{diagnostic}");
            let start = &diagnostic["range"]["start"];
            (
                start["line"].as_u64().unwrap(),
                start["column"].as_u64().unwrap(),
                diagnostic["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(output.status.success(), errors.is_empty(), "{report}");
    assert_eq!(report["ok"], errors.is_empty(), "{report}");
    errors
}

const PRELUDE: &str = r#"local host = require("@fino/host")
local ctx, argv = host.arguments(...)
local fs, http, process, sse, task, tcp = require("@fino/fs"), require("@fino/http"), require("@fino/process"), require("@fino/sse"), require("@fino/task"), require("@fino/tcp")
local lune, sqlite = require("@lune/process"), require("@fino/sqlite")
local scope: any = nil
"#;

fn script_errors(mode: &str, body: &str) -> Vec<(u64, u64, String)> {
    errors(&format!("{mode}\n-- fino: script\n{PRELUDE}{body}\n"))
}

#[test]
fn unknown_keys_in_option_literals_fail_in_every_checked_mode() {
    let run = "cwd, env, grace, input, max_output, on_limit, stderr, stdout, timeout";
    for (call, key, hint, accepted) in [
        (
            "process.run(ctx, argv, {timeout_ms = 1})",
            "timeout_ms",
            " Did you mean 'timeout'?",
            run,
        ),
        (
            "process.shell(ctx, 'true', nil, {workdir = '.'})",
            "workdir",
            "",
            run,
        ),
        (
            "ctx.process.run(argv, {timeout_ms = 1})",
            "timeout_ms",
            " Did you mean 'timeout'?",
            run,
        ),
        (
            "process.spawn(ctx, scope, argv, {cwdd = '.'})",
            "cwdd",
            " Did you mean 'cwd'?",
            "cwd, env, grace",
        ),
        (
            "process.spawn_shell(ctx, scope, 'true', nil, {input = ''})",
            "input",
            "",
            "cwd, env, grace",
        ),
        (
            "process.pipeline(ctx, scope, {argv}, {input = ''})",
            "input",
            "",
            "cwd, env, grace",
        ),
        (
            "process.spawn_pty(ctx, scope, argv, {cwd = '.', row = 1})",
            "row",
            " Did you mean 'rows'?",
            "columns, cwd, env, grace, rows",
        ),
        (
            "fs.mkdir(ctx, 'a', {parent = true})",
            "parent",
            " Did you mean 'parents'?",
            "parents",
        ),
        (
            "fs.rmdir(ctx, 'a', {force = true})",
            "force",
            "",
            "recursive",
        ),
        (
            "fs.copy_file(ctx, 'a', 'b', {recursive = true})",
            "recursive",
            "",
            "overwrite",
        ),
        (
            "fs.copy_dir(ctx, 'a', 'b', {parents = true})",
            "parents",
            "",
            "overwrite",
        ),
        (
            "fs.move_file(ctx, 'a', 'b', {replace = true})",
            "replace",
            "",
            "overwrite",
        ),
        (
            "http.request(ctx, scope, 'http://a', {header = {}})",
            "header",
            " Did you mean 'headers'?",
            "body, headers, max_redirects, method",
        ),
        (
            "sse.open(ctx, scope, 'http://a', {timeout = 1})",
            "timeout",
            "",
            "body, headers, max_redirects, method",
        ),
        (
            "tcp.connect(ctx, scope, 'a', 1, {ssl = true})",
            "ssl",
            "",
            "tls, ttl",
        ),
        (
            "sqlite.with_open(ctx, 'a.db', function(_db) end, {busy_timeout_ms = 1})",
            "busy_timeout_ms",
            " Did you mean 'busy_timeout'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_open(ctx, 'a.db', function(_db) end, {syncronous = 'full'})",
            "syncronous",
            " Did you mean 'synchronous'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_open(ctx, 'a.db', function(_db) end, {synchronous = 'full', busy_timeout_ms = 1})",
            "busy_timeout_ms",
            " Did you mean 'busy_timeout'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_open(ctx, 'a.db', function(_db) end, {busy_timeout = 1, syncronous = 'full'})",
            "syncronous",
            " Did you mean 'synchronous'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_read_only(ctx, 'a.db', function(_db) end, {busy_timeout_ms = 1})",
            "busy_timeout_ms",
            " Did you mean 'busy_timeout'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_read_only(ctx, 'a.db', function(_db) end, {syncronous = 'full'})",
            "syncronous",
            " Did you mean 'synchronous'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_read_only(ctx, 'a.db', function(_db) end, {synchronous = 'full', busy_timeout_ms = 1})",
            "busy_timeout_ms",
            " Did you mean 'busy_timeout'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_read_only(ctx, 'a.db', function(_db) end, {busy_timeout = 1, syncronous = 'full'})",
            "syncronous",
            " Did you mean 'synchronous'?",
            "busy_timeout, synchronous",
        ),
        (
            "sqlite.with_open(ctx, 'a.db', function(db) db:transaction(function(_tx) end, {modes = 'immediate'}) end)",
            "modes",
            " Did you mean 'mode'?",
            "mode",
        ),
        (
            "lune.exec('a', {}, {shell = true})",
            "shell",
            "",
            "cwd, env, stdio",
        ),
        (
            "lune.exec('a', {}, {stdio = {stdinn = 'x'}})",
            "stdinn",
            " Did you mean 'stdin'?",
            "stderr, stdin, stdout",
        ),
    ] {
        let expected = format!("Unknown option '{key}'.{hint} Accepted options: {accepted}");
        for mode in ["--!strict", "--!nonstrict", ""] {
            let found = script_errors(mode, call);
            let column = call.find(&format!("{key} =")).unwrap() as u64 + 1;
            assert_eq!(found, [(8, column, expected.clone())], "{mode} {call}");
        }
        assert_eq!(script_errors("--!nocheck", call), [], "{call}");
    }
}

#[test]
fn a_long_key_or_one_with_control_characters_stays_readable() {
    let found = script_errors("", r#"process.run(ctx, argv, {["a\n\27[31m"] = 1})"#);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0]
            .2
            .starts_with(r"Unknown option 'a\n\027[31m'. Accepted"),
        "{found:?}"
    );
    let long = "k".repeat(1_000_000);
    let found = script_errors("", &format!("process.run(ctx, argv, {{{long} = 1}})"));
    assert_eq!(found.len(), 1, "{:?}", found.len());
    assert!(found[0].2.len() < 300, "{}", found[0].2.len());
}

#[test]
fn literals_with_a_known_option_type_are_checked_where_they_are_written() {
    for body in [
        "local options: process.RunOptions = {timeout_ms = 1}",
        "local function options(): process.RunOptions return {timeout_ms = 1} end",
        "process.run(ctx, argv, if #argv > 0 then {timeout_ms = 1} else nil)",
        "process.run(ctx, argv, ({timeout_ms = 1}))",
        "process.run(ctx, argv, {['timeout_ms'] = 1})",
        "local function run(options: process.RunOptions?) return process.run(ctx, argv, options) end\nrun({timeout_ms = 1})",
    ] {
        let found = script_errors("--!strict", body);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].2.starts_with("Unknown option 'timeout_ms'."),
            "{found:?}"
        );
    }
}

#[test]
fn accepted_literals_and_tables_built_elsewhere_pass() {
    for body in [
        "process.run(ctx, argv, {cwd = '.', env = {ANY_NAME = 'x', OTHER = false}, input = '', max_output = 1, timeout = 0.5, stdout = 'inherit', stderr = 'capture'})",
        "process.spawn_pty(ctx, scope, argv, {cwd = '.', env = {A = 'b'}, rows = 1, columns = 1})",
        "http.request(ctx, scope, 'http://a', {headers = {{name = 'a', value = 'b'}}})",
        "tcp.connect(ctx, scope, 'a', 1, {tls = true, ttl = 1})",
        "lune.exec('a', {}, {env = {A = 'b'}, stdio = {stdin = 'x'}})",
        "lune.exec('a', {}, {stdio = 'default'})",
        // The checker does not know what is in this table.
        "local settings: any = {timeout_ms = 1}\nprocess.run(ctx, argv, settings)",
        // An intersection declares the extra key.
        "type Mine = process.RunOptions & {label: string}\nlocal mine: Mine = {timeout = 1, label = 'x'}\nprint(mine.label)",
        // Option types that a script declares keep Luau's usual rules.
        "type Options = {name: string?}\nlocal function greet(options: Options) return options.name end\ngreet({name = 'a', other = 1})",
        // A context stand-in may hold more than one function needs.
        "fs.read({fs = {read = function(_path: string) return '' end, extra = true}, calls = 0}, 'a')",
        "process.run(ctx, argv, {timeout_ms = 1} :: any)",
    ] {
        assert_eq!(script_errors("--!strict", body), [], "{body}");
    }
}

#[test]
fn a_missing_function_names_its_module_and_the_closest_key() {
    for (body, expected) in [
        (
            "require('@fino/io').write_lin(ctx, 'a')",
            "Module '@fino/io' has no 'write_lin'. Did you mean 'write_line'?",
        ),
        (
            "fs.readLines(ctx, 'a')",
            "Module '@fino/fs' has no 'readLines'. Did you mean 'read_lines'?",
        ),
        (
            "fs.read_file(ctx, 'a')",
            "Module '@fino/fs' has no 'read_file'. Did you mean 'read'?",
        ),
        (
            "fs.Read(ctx, 'a')",
            "Module '@fino/fs' has no 'Read'. Did you mean 'read'?",
        ),
        ("http.get(ctx, 'a')", "Module '@fino/http' has no 'get'."),
        (
            "require('@fino/json').parse('1')",
            "Module '@fino/json' has no 'parse'.",
        ),
        (
            "require('@fino/regex').finds('a', 'b')",
            "Module '@fino/regex' has no 'finds'. Did you mean 'find'?",
        ),
    ] {
        let found = script_errors("--!strict", body);
        let messages: Vec<_> = found.iter().map(|error| error.2.as_str()).collect();
        assert_eq!(messages, [expected], "{body}");
        assert_eq!(found[0].0, 8);
    }
}

#[test]
fn a_missing_key_in_the_scripts_own_table_keeps_the_analyzer_text() {
    let found = errors("--!strict\nlocal t = table.freeze({write = 1})\nreturn t.writ\n");
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].2,
        "Key 'writ' not found in table '{ read write: number }'"
    );
}

#[test]
fn excess_arguments_name_the_standard_module_and_point_to_the_extra_value() {
    let source = r#"--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)
local paths = path
local join = paths["join"]
print(path.join(ctx, "a", "b", "extra"))
print(join(ctx, "a", "b", "extra"))
print(require("@fino/path").join(ctx, "a", "b", "extra"))
"#;
    let message = "Function from '@fino/path' takes at most 3 arguments, got 4.";
    let expected: Vec<_> = source
        .lines()
        .enumerate()
        .filter_map(|(line, text)| {
            text.find("\"extra\"")
                .map(|column| (line as u64 + 1, column as u64 + 1, message.to_owned()))
        })
        .collect();
    assert_eq!(errors(source), expected);
}

#[test]
fn excess_argument_checks_count_receivers_and_fixed_expansions() {
    let diagnostics = script_errors(
        "--!strict",
        r#"local path = require("@fino/path")
local json = require("@fino/json")
local function pair(): (string, string)
    return "b", "c"
end
json:encode()
json:encode("extra")
print(path.join(ctx, "a", pair()))
print(path.join(ctx, "a", (pair())))
process.run(ctx, argv)
process.run(ctx, argv, nil, "extra")
local function spread(...: string)
    print(path.join(ctx, "a", "b", "extra", ...))
end
local function prepend(...: string): (string, ...string)
    return "extra", ...
end
spread("another")
print(path.join(ctx, "a", "b", prepend("more")))"#,
    );
    let messages: Vec<_> = diagnostics
        .iter()
        .map(|(_, _, text)| text.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "Function from '@fino/json' takes at most 1 argument, got 2 (including the receiver).",
            "Function from '@fino/path' takes at most 3 arguments, got 4.",
            "Function from '@fino/process' takes at most 3 arguments, got 4.",
            "Function from '@fino/path' takes at most 3 arguments, got at least 4.",
            "Function from '@fino/path' takes at most 3 arguments, got at least 4.",
        ]
    );
}

#[test]
fn excess_argument_checks_leave_unproven_calls_to_luau() {
    let diagnostics = script_errors(
        "--!strict",
        r#"local path = require("@fino/path")
local function none(): ()
end
local function spread(...: string)
    print(path.join(ctx, "a", "b", ...))
end
local function own(_context: unknown, base: string, _child: string): string
    return base
end
print(path.join(ctx, "a", "b", none()))
print(own(ctx, "a", "b", "extra"))
local function collect(...: string)
    return {...}
end
print(collect("a", "b", "c"))
spread("c")
do
    local path = {join = own}
    print(path.join(ctx, "a", "b", "extra"))
end
local typed: typeof(path.join) = own
print(typed(ctx, "a", "b", "extra"))
local overloaded: typeof(path.join) & ((typeof(ctx), string, string, string) -> string) = path.join
print(overloaded(ctx, "a", "b", "extra"))
lune.exec("unused", {}, nil, "extra")
local rebound = path.join
rebound = own
print(rebound(ctx, "a", "b", "extra"))
local function foreign(path: typeof(path))
    print(path.join(ctx, "a", "b", "extra"))
end
foreign(path)"#,
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_replaced_standard_export_is_not_a_known_callee() {
    let diagnostics = script_errors(
        "--!strict",
        r#"local path = require("@fino/path")
local alias = path
function alias.join(_ctx: unknown, base: string, _child: string): string
    return base
end
print(path.join(ctx, "a", "b", "extra"))"#,
    );
    assert_eq!(diagnostics, []);
}

#[test]
fn escaped_standard_exports_may_be_replaced_in_the_script_or_an_import() {
    let entry = r#"--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)
local function own(_ctx: unknown, _base: string, child: string, extra: string?): string
    return extra or child
end
"#;
    let call = r#"print(path.join(ctx, "a", "b", "extra"))"#;
    for local_write in [
        r#"local alias: any = path
local write = rawset
write(alias, "join", own)"#,
        r#"local holder = {module = path}
rawset(holder.module :: any, "join", own)"#,
        r#"local holder: {[any]: boolean} = {[path] = true}
local key: any = next(holder)
rawset(key, "join", own)"#,
        r#"local holder: {[any]: boolean} = {}
holder[path] = true
local key: any = next(holder)
rawset(key, "join", own)"#,
    ] {
        assert_eq!(errors(&format!("{entry}{local_write}\n{call}")), []);
    }

    let patch = r#"local path = require("@fino/path")
path.join = function(_ctx: unknown, _base: string, child: string, extra: string?): string
    return extra or child
end
return {}
"#;
    for mode in ["--!strict", "--!nocheck"] {
        let module = format!("{mode}\n{patch}");
        assert_eq!(
            errors_with_modules(
                &format!("{entry}require('./patch')\n{call}"),
                &[("patch.luau", &module)],
            ),
            [],
            "{mode}"
        );
    }
}
