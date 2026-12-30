//! Luau raises errors as C++ exceptions. These run the built runner, whose
//! link carries its own C++ and unwinding runtimes on some targets, to check
//! that errors still unwind through native code, host calls and coroutines.
use std::{fs, path::Path, process::Command};

const CAUGHT: &str = r#"local json = require("@fino/json")

local function fail(depth: number)
    if depth == 0 then
        error({code = 7})
    end
    return fail(depth - 1) + 1
end

local function recurse(n: number): number
    return recurse(n + 1) + 1
end

local marker = {code = 7}
local ok, value = pcall(fail, 50)
print("table error", ok, type(value), value.code)

local kept = 0
for i = 1, 20000 do
    local caught, message = pcall(error, marker)
    if not caught and message == marker then
        kept += 1
    end
end
print("error values kept", kept)

local hostOk, hostError = pcall(json.decode, "{")
print("host error", hostOk, tostring(hostError):match("^[^\n]*"))

local overflowOk, overflow = pcall(recurse, 1)
print("overflow", overflowOk, tostring(overflow):match("stack overflow") ~= nil)

local wrapped = coroutine.wrap(function()
    coroutine.yield(1)
    error("from a coroutine", 0)
end)
print("resumed", wrapped())
print("coroutine error", pcall(wrapped))

local loud = setmetatable({}, {__tostring = function()
    error(marker)
end})
local printOk, printError = pcall(print, loud)
print("tostring error", printOk, printError == marker)
"#;

const UNCAUGHT: &str = r#"local function inner(value: number)
    error("failure " .. value)
end

local function outer()
    inner(41 + 1)
end

outer()
"#;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there.
fn lf(stdout: Vec<u8>) -> String {
    let text = String::from_utf8(stdout).unwrap();
    if cfg!(windows) {
        text.replace("\r\n", "\n")
    } else {
        text
    }
}

fn run(dir: &Path, script: &str) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .arg(script)
        .output()
        .unwrap();
    (
        output.status.code(),
        lf(output.stdout),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn caught_errors_keep_their_values_through_every_kind_of_frame() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("caught.luau"), CAUGHT).unwrap();
    let (status, stdout, stderr) = run(dir.path(), "caught.luau");
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (
            Some(0),
            "table error\tfalse\ttable\t7\n\
             error values kept\t20000\n\
             host error\tfalse\truntime error: json.decode: EOF while parsing an object at line 1 column 1\n\
             overflow\tfalse\ttrue\n\
             resumed\t1\n\
             coroutine error\tfalse\tfrom a coroutine\n\
             tostring error\tfalse\ttrue\n",
            ""
        )
    );
}

#[test]
fn an_uncaught_error_reports_each_luau_frame() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("uncaught.luau"), UNCAUGHT).unwrap();
    let (status, stdout, stderr) = run(dir.path(), "uncaught.luau");
    // The runner names the script by its canonical path.
    let parent = dir.path().canonicalize().unwrap().join("");
    let stderr = stderr.replace(parent.to_str().unwrap(), "");
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (
            Some(1),
            "",
            "runtime error: uncaught.luau:2: failure 42\n\
             stack traceback:\n\
             \t[C]: in ?\n\
             \t[C]: in function 'error'\n\
             \tuncaught.luau:2: in function 'inner'\n\
             \tuncaught.luau:6: in function 'outer'\n\
             \tuncaught.luau:9: in function <uncaught.luau:1>\n"
        )
    );
}

/// The line of `stdlib/array.luau` that holds `text`.
fn array_line(text: &str) -> usize {
    let source = include_str!("../stdlib/array.luau");
    1 + source.lines().position(|line| line.contains(text)).unwrap()
}

#[test]
fn an_error_under_a_standard_module_reports_the_frames_of_that_module() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap().join("");
    let report = |script: &str, source: &str| {
        fs::write(dir.path().join(script), source).unwrap();
        let (status, stdout, stderr) = run(dir.path(), script);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{stderr}");
        stderr.replace(parent.to_str().unwrap(), "")
    };
    let call = array_line("local value = f(values[index])");
    assert_eq!(
        report(
            "through.luau",
            "local array = require(\"@fino/array\")\n\
             local function failing()\n    error(\"from the callback\")\nend\n\
             array.map(failing, {1})\n"
        ),
        format!(
            "runtime error: through.luau:3: from the callback\n\
             stack traceback:\n\
             \t[C]: in ?\n\
             \t[C]: in function 'error'\n\
             \tthrough.luau:3: in function 'failing'\n\
             \t@fino/array.luau:{call}: in function 'map'\n\
             \tthrough.luau:5: in function <through.luau:1>\n"
        )
    );
    let check = array_line("\"array.map callback returned nil\"");
    assert_eq!(
        report(
            "inside.luau",
            "local array = require(\"@fino/array\")\n\
             array.map(function()\n    return nil\nend, {1})\n"
        ),
        format!(
            "runtime error: @fino/array.luau:{check}: array.map callback returned nil\n\
             stack traceback:\n\
             \t[C]: in ?\n\
             \t[C]: in function 'assert'\n\
             \t@fino/array.luau:{check}: in function 'map'\n\
             \tinside.luau:2: in function <inside.luau:1>\n"
        )
    );
}
