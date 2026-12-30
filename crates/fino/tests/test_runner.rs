use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn report(output: &Output, code: i32) -> Value {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {output:?}"))
}

#[test]
fn discovers_and_filters_the_strict_reference_project_from_a_subdirectory() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/reference-project");
    for file in [
        "fino.toml",
        "main.luau",
        "verify.luau",
        "sample.txt",
        "src/lines.luau",
        "tests/lines.test.luau",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(reference.join(file), path).unwrap();
    }
    for file in ["main.luau", "verify.luau", "tests/lines.test.luau"] {
        let output = run(root, &["check", file]);
        assert!(output.status.success(), "{output:?}");
    }
    let output = run(root, &["tasks", "run", "report"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"sample.txt: 2 lines\n");

    let nested = root.join("src");
    let cases = report(&run(&nested, &["test", "--json"]), 0);
    assert_eq!(cases["passed"], 2);
    assert_eq!(cases["failed"], 0);
    let tests = cases["tests"].as_array().unwrap();
    assert_eq!(tests[0]["name"], "counts a final line without a newline");
    assert_eq!(tests[1]["name"], "counts the sample file");
    assert_eq!(tests[1]["file"], "tests/lines.test.luau");
    assert_eq!(tests[1]["status"], "passed");

    let output = run(
        &nested,
        &[
            "test",
            "../tests/lines.test.luau",
            "--filter",
            "tests/lines.test.luau::counts the sample",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let message = String::from_utf8(output.stdout).unwrap();
    assert!(message.contains("::counts the sample file"), "{message}");
    assert!(message.contains("1 passed, 0 failed"), "{message}");
    assert!(!message.contains("final line"), "{message}");
}

#[test]
fn reports_case_failures_and_suite_errors_without_corrupting_the_json_stream() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let inherited = if cfg!(unix) {
        r#"
        local process = require("@fino/process")
        local result = process.run(ctx, {"/bin/sh", "-c", "printf inherited-log"},
            {stdout = "inherit"})
        assert(result.success)
        "#
    } else {
        ""
    };
    let tests = r#"
local test = require("@fino/test")
local io = require("@fino/io")
print("suite log")
return {
    a_failure = function(ctx)
        io.write(ctx, "provider log")
        INHERITED
        test.equal(3, "3")
    end,
    z_pass = function()
        test.throws(function() error("deliberate boom") end, "boom")
    end,
}
"#;
    fs::write(
        root.join("cases.test.luau"),
        tests.replace("INHERITED", inherited),
    )
    .unwrap();
    fs::write(root.join("broken.test.luau"), "return {").unwrap();
    fs::write(root.join("wrong.test.luau"), "return { ok = true }").unwrap();
    fs::write(root.join("ignored.luau"), "error('must not be discovered')").unwrap();
    let output = run(root, &["test", "--json"]);
    let cases = report(&output, 1);
    assert_eq!(cases["passed"], 1);
    assert_eq!(cases["failed"], 1);
    assert_eq!(cases["suite_errors"][0]["file"], "broken.test.luau");
    assert_eq!(cases["suite_errors"][1]["file"], "wrong.test.luau");
    assert!(
        cases["suite_errors"][1]["error"]
            .as_str()
            .unwrap()
            .contains("named functions")
    );
    let failure = &cases["tests"][0];
    assert_eq!(failure["status"], "failed");
    let error = failure["error"].as_str().unwrap();
    assert!(error.contains("cases.test.luau:"), "{error}");
    assert!(
        error.contains("expected \"3\" (string), got 3 (number)"),
        "{error}"
    );
    assert_eq!(cases["tests"][1]["status"], "passed");
    let logged = String::from_utf8_lossy(&output.stderr);
    assert!(
        logged.contains("suite log") && logged.contains("provider log"),
        "{logged}"
    );
    #[cfg(unix)]
    assert!(logged.contains("inherited-log"), "{logged}");
}

#[test]
fn returns_status_two_for_no_matches_invalid_options_and_missing_paths() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::write(
        root.join("direct.luau"),
        "return { example = function() end }",
    )
    .unwrap();
    let no_files = report(&run(root, &["test", "--json"]), 2);
    assert_eq!(
        no_files,
        json!({"passed": 0, "failed": 0, "tests": [], "suite_errors": []})
    );
    let no_cases = report(
        &run(
            root,
            &["test", "direct.luau", "--filter", "absent", "--json"],
        ),
        2,
    );
    assert_eq!(no_files, no_cases);
    for args in [
        ["test", "--filter"],
        ["test", "--unrecognized"],
        ["test", "missing.luau"],
    ] {
        let output = run(root, &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            output.stdout.is_empty() && !output.stderr.is_empty(),
            "{output:?}"
        );
    }
}

#[test]
fn equal_compares_plain_tables_and_buffers_by_content_and_reports_the_first_difference() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::write(root.join("equal.test.luau"), EQUAL_SUITE).unwrap();
    fs::write(root.join("fino.toml"), "").unwrap();
    let checked = run(root, &["check", "equal.test.luau"]);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let cases = report(&run(root, &["test", "--json"]), 1);
    assert_eq!(cases["passed"], 9, "{cases:#}");
    assert_eq!(cases["failed"], 1, "{cases:#}");
    // The error names the line of the call, not a line of the module.
    let error = cases["tests"][0]["error"].as_str().unwrap();
    assert!(
        error.contains(
            "equal.test.luau:24: .rows[2].name: expected \"b\" (string), got \"c\" (string)"
        ),
        "{error}"
    );
}

const EQUAL_SUITE: &str = r##"--!strict
local json = require("@fino/json")
local test = require("@fino/test")

local function differs(actual: unknown, expected: unknown, message: string)
    local ok, err = pcall(test.equal, actual, expected)
    assert(not ok, "expected a difference: " .. message)
    local text = tostring(err)
    assert(string.sub(text, -#message) == message, `got {text}\nwant {message}`)
end

local function contains(text: string, part: string)
    assert(string.find(text, part, 1, true) ~= nil, `got {text}\nwant {part}`)
end

local function message(actual: unknown, expected: unknown): string
    local ok, err = pcall(test.equal, actual, expected)
    assert(not ok, "expected a difference")
    return tostring(err)
end

return {
    ["a failure at the call site"] = function()
        test.equal(json.decode('{"rows":[{"name":"a"},{"name":"c"}]}'), {rows = {{name = "a"}, {name = "b"}}})
    end,
    ["equal contents"] = function()
        local text = '{"rows":[{"n":1,"tags":["x",null]}],"empty":{}}'
        test.equal(json.decode(text), json.decode(text))
        test.equal(json.decode(text), {empty = {}, rows = {{tags = {"x", json.null} :: {unknown}, n = 1}}})
        test.equal(table.freeze({1, 2}), {1, 2})
        test.equal({[1.5] = true, [-1] = false}, {[-1] = false, [1.5] = true})
        -- JSON arrays are plain tables, so an empty array equals an empty object.
        test.equal(json.decode("[]"), json.decode("{}"))
    end,
    ["scalars keep their messages"] = function()
        differs(1, 2, "expected 2 (number), got 1 (number)")
        differs(nil, false, "expected false (boolean), got nil (nil)")
        differs("a\nb", "a", [[expected "a" (string), got "a\nb" (string)]])
        contains(message(0 / 0, 0 / 0), "expected nan (number), got nan (number)")
    end,
    ["paths"] = function()
        differs({a = {1, 2, 3}}, {a = {1, 2}}, ".a[3]: expected nil (nil), got 3 (number)")
        differs({a = 1}, {a = 1, ["b c"] = 2}, [[["b c"]: expected 2 (number), got nil (nil)]])
        differs({["x\ny"] = 1}, {["x\ny"] = 2}, [[["x\ny"]: expected 2 (number), got 1 (number)]])
        -- Number keys outside the array part.
        differs({1, 2, [1.5] = 1}, {1, 2, [1.5] = 2}, "[1.5]: expected 2 (number), got 1 (number)")
        differs({1, [0] = 1}, {1, [0] = 2}, "[0]: expected 2 (number), got 1 (number)")
        differs({[true] = 1}, {[true] = 2}, "[true]: expected 2 (number), got 1 (number)")
        contains(message(json.decode('{"a":null}'), {}), ".a: expected nil (nil), got ")
        contains(message({}, 1), "expected 1 (number), got table: ")
    end,
    ["the first difference does not depend on insertion order"] = function()
        local forward: {[any]: number}, backward: {[any]: number} = {}, {}
        for index = 1, 50 do
            forward["k" .. index] = index
            backward["k" .. 51 - index] = 0
        end
        differs(forward, backward, ".k1: expected 0 (number), got 1 (number)")
        forward[7] = 1
        differs(forward, backward, "[7]: expected nil (nil), got 1 (number)")
    end,
    ["cycles and shared tables"] = function()
        local function ring(value: number): any
            local first: any = {value = 1}
            first.next = {value = value, next = first}
            return first
        end
        test.equal(ring(2), ring(2))
        differs(ring(3), ring(2), ".next.value: expected 2 (number), got 3 (number)")
        -- Rings of different lengths repeat only after every pair of nodes.
        local function long_ring(length: number): any
            local first: any = {}
            local last = first
            for _ = 2, length do
                last.next = {}
                last = last.next
            end
            last.next = first
            return first
        end
        test.equal(long_ring(300), long_ring(301))
        -- One table compared with two others is compared with each of them.
        local both = {1}
        differs({a = both, b = both}, {a = {1}, b = {2}}, ".b[1]: expected 2 (number), got 1 (number)")
        local function shared(leaf: number): any
            local node: any = {leaf}
            for _ = 1, 60 do
                node = {node, node}
            end
            return node
        end
        -- 2^60 paths, 61 pairs.
        test.equal(shared(1), shared(1))
        contains(message(shared(1), shared(2)), "[1]: expected 2 (number), got 1 (number)")
    end,
    ["buffers"] = function()
        test.equal(buffer.fromstring("abc"), buffer.fromstring("abc"))
        test.equal({buffer.fromstring("abc")}, {buffer.fromstring("abc")})
        differs(buffer.fromstring("abc"), buffer.fromstring("abd"), "first difference at offset 2: expected 100, got 99")
        differs(buffer.fromstring("ab"), buffer.fromstring("abc"), "first difference at offset 2: expected 99, got the end")
    end,
    ["tables with a metatable compare with =="] = function()
        local meta = {}
        local a, b = setmetatable({1}, meta), setmetatable({1}, meta)
        test.equal(a, a)
        contains(message(a, b), "(table with a metatable)")
        contains(message({1}, a), "(table with a metatable), got table: ")
        local by_id = {__eq = function(left: any, right: any) return left.id == right.id end}
        test.equal({setmetatable({id = 1, note = "a"}, by_id)}, {setmetatable({id = 1, note = "b"}, by_id)} :: any)
    end,
    ["long values are shortened around the difference"] = function()
        local text = string.rep("a", 100000)
        local found = message({text .. "x" .. text}, {text .. "y" .. text})
        assert(#found < 700, tostring(#found))
        contains(found, "aaay")
        contains(found, "aaax")
        contains(found, "first difference at byte 100001")
        differs("b" .. text, "b" .. text .. "c", "first difference at byte 100002")
    end,
    ["deep paths are shortened"] = function()
        local function deep(value: number): any
            local node: any = {last = value}
            for _ = 1, 100000 do
                node = {some_field = node}
            end
            return node
        end
        test.equal(deep(1), deep(1))
        local found = message(deep(1), deep(2))
        assert(#found < 700, tostring(#found))
        contains(found, ".last: expected 2 (number), got 1 (number)")
    end,
}
"##;
