//! Runs the WebAssembly build in Node with the cases of the cookbook.
//!
//! ```sh
//! fino scripts/playground.luau build
//! cargo test --locked --manifest-path crates/fino-playground/Cargo.toml --target-dir target -- --include-ignored --nocapture
//! ```

#[path = "../../fino/tests/cookbook/harness.rs"]
mod harness;
#[path = "../../fino/tests/cookbook/http.rs"]
mod http;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// Modules without a provider in the playground. Some scripts use
/// `@fino/process` only for `process.exit`, which works.
const MISSING_MODULES: [&str; 4] = ["http", "mcp", "sqlite", "tcp"];
const MISSING_FILE_FUNCTIONS: [&str; 3] = ["copy_dir", "hard_link", "watch"];

/// Cases that cannot pass although their script needs nothing of the above.
const KNOWN_FAILURES: [(&str, &str); 4] = [
    (
        "count-lines / goes on after a directory that cannot be read",
        "the files are held in JavaScript, where a name is always Unicode text",
    ),
    (
        "find-duplicates / files over 16 MiB",
        "the files of the case take more than the 64 MiB that a script gets",
    ),
    (
        "replace-in-files / write that fails",
        "the case looks for the process of the runner in /proc",
    ),
    (
        "search-files / goes on after a directory that cannot be read",
        "the files are held in JavaScript, where a name is always Unicode text",
    ),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A stand-in for the `fino` command that runs the module.
fn fino() -> String {
    let cli = root().join("target/playground/dist/cli.mjs");
    assert!(
        cli.is_file(),
        "run `fino scripts/playground.luau build` first"
    );
    cli.into_os_string().into_string().unwrap()
}

/// The harness leaves out scripts that need one of these.
fn feature_enabled(_: &str) -> bool {
    false
}

/// The lock file of this crate is apart from the one of `fino`. A version that
/// only one of them has would make the page behave unlike the command.
#[test]
fn the_locked_versions_are_those_of_fino() {
    let packages = |path: &str| -> BTreeSet<String> {
        let text = fs::read_to_string(root().join(path)).unwrap();
        let lock: toml::Table = toml::from_str(&text).unwrap();
        lock["package"]
            .as_array()
            .unwrap()
            .iter()
            .map(|package| format!("{} {}", package["name"], package["version"]))
            .filter(|package| !package.contains("fino-playground"))
            .collect()
    };
    let here = packages("crates/fino-playground/Cargo.lock");
    let there = packages("Cargo.lock");
    let other: Vec<&String> = here.difference(&there).collect();
    assert!(other.is_empty(), "not in the root Cargo.lock: {other:?}");
}

fn needs_an_operating_system(source: &str) -> bool {
    let calls = |module: &str| {
        let call = regex::Regex::new(&format!(r"\b{module}\.(\w+)")).unwrap();
        call.captures_iter(source)
            .map(|found| found[1].to_owned())
            .collect::<Vec<_>>()
    };
    MISSING_MODULES
        .iter()
        .any(|name| source.contains(&format!("@fino/{name}")))
        // A tool that `fino mcp serve` runs.
        || source.contains("mcp serve")
        || calls("process").iter().any(|name| name != "exit")
        || calls("fs")
            .iter()
            .any(|name| MISSING_FILE_FUNCTIONS.contains(&name.as_str()))
}

/// Every script that uses nothing the playground lacks behaves in it as its
/// cases say, which are the ones that the `fino` command passes.
#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn cookbook_scripts_pass_their_cases() {
    let cookbook = root().join("crates/fino/examples/cookbook");
    let mut scripts = 0;
    let mut chosen = Vec::new();
    for entry in fs::read_dir(&cookbook).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "luau")
        {
            scripts += 1;
            if !needs_an_operating_system(&fs::read_to_string(&path).unwrap()) {
                chosen.push(path.file_stem().unwrap().to_str().unwrap().to_owned());
            }
        }
    }
    chosen.sort();
    let report = harness::run(&cookbook, Some(&chosen.join(",")));
    println!("{}", report.summary);
    let (known, unexpected): (Vec<&String>, Vec<&String>) =
        report.failures.iter().partition(|failure| {
            KNOWN_FAILURES
                .iter()
                .any(|(case, _)| failure.starts_with(&format!("{case}:")))
        });
    let failed: BTreeSet<&str> = report
        .failures
        .iter()
        .filter_map(|failure| failure.split([' ', ':']).next())
        .collect();
    chosen.retain(|name| !failed.contains(name.as_str()));
    println!(
        "{} of {scripts} scripts pass all their cases in the playground:\n{}",
        chosen.len(),
        chosen.join(" ")
    );
    assert!(unexpected.is_empty(), "\n\n{unexpected:#?}");
    assert_eq!(
        known.len(),
        KNOWN_FAILURES.len(),
        "a case in KNOWN_FAILURES passes now"
    );
}

#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn a_call_that_needs_an_operating_system_names_itself() {
    for (call, name) in [
        ("require('@fino/process').run(ctx, {'ls'})", "process.run"),
        ("require('@fino/process').shell(ctx, 'ls')", "process.run"),
        (
            "require('@fino/task').scope(ctx, function(scope) \
             require('@fino/process').spawn(ctx, scope, {'ls'}) end)",
            "process.spawn",
        ),
        (
            "require('@fino/task').scope(ctx, function(scope) \
             require('@fino/process').pipeline(ctx, scope, {{'ls'}}) end)",
            "process.pipeline",
        ),
        (
            "require('@fino/task').scope(ctx, function(scope) \
             require('@fino/fs').watch(ctx, scope, '.') end)",
            "fs.watch",
        ),
        (
            "require('@fino/http').request(ctx, {url = 'http://localhost'})",
            "http.request",
        ),
        (
            "require('@fino/tcp').connect(ctx, nil :: any, 'localhost', 1)",
            "tcp.connect",
        ),
        (
            "require('@fino/sqlite').with_open(ctx, 'a.db', print)",
            "sqlite.with_open",
        ),
        (
            "require('@fino/fs').hard_link(ctx, 'a', 'b')",
            "fs.hard_link",
        ),
        ("require('@fino/fs').copy_dir(ctx, 'a', 'b')", "fs.copy_dir"),
    ] {
        let (status, _, stderr) = run(&format!("local ctx = ...\n{call}\n"), "10");
        assert_eq!(status, Some(1), "{call}: {stderr}");
        assert!(
            stderr.contains(&format!(
                "{name} is not available in the playground. Install Fino to run this script."
            )),
            "{call}: {stderr}"
        );
    }
}

fn run(source: &str, timeout: &str) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(fino())
        .arg("main.luau")
        .current_dir(dir.path())
        .env("FINO_PLAYGROUND_TIMEOUT", timeout)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (status.code(), text(stdout), text(stderr))
}

/// `fino check` runs the checker on a thread, which this build does not have.
#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn check_reports_what_the_command_reports() {
    let check = |path: &Path| {
        let output = Command::new(fino())
            .args(["check", path.file_name().unwrap().to_str().unwrap()])
            .current_dir(path.parent().unwrap())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        (output.status.code(), stderr)
    };
    let mut scripts: Vec<PathBuf> = fs::read_dir(root().join("crates/fino/examples/cookbook"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "luau")
        })
        .collect();
    scripts.sort_by_key(|path| std::cmp::Reverse(fs::metadata(path).unwrap().len()));
    for path in &scripts[..5] {
        assert_eq!(check(path), (Some(0), String::new()), "{}", path.display());
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.luau");
    let nested =
        |open: &str, close: &str, depth| format!("{}1{}", open.repeat(depth), close.repeat(depth));
    for (source, expected) in [
        (
            "local wrong: number = 'text'".to_owned(),
            "main.luau:2:23: TypeError: ",
        ),
        (
            format!("print({})", nested("(", ")", 900)),
            "Code is too complex to typecheck!",
        ),
        (
            format!("print({})", nested("{", "}", 30_000)),
            "SyntaxError: Exceeded allowed recursion depth",
        ),
        // The search for imports goes deeper here than the stack of Node.
        (
            format!("require('@fino/json')\nprint({}1)", "1 + ".repeat(30_000)),
            "The script is nested too deeply for the playground.",
        ),
    ] {
        fs::write(&path, format!("--!strict\n{source}\n")).unwrap();
        let (status, stderr) = check(&path);
        let start: String = stderr.chars().take(300).collect();
        assert_eq!(status, Some(1), "{start}");
        assert!(stderr.contains(expected), "{expected}: {start}");
    }
}

/// The build machine compiles the Taro compiler and its libraries to bytecode.
/// This runs both on a target with 32 bits, and the line table that fino sets.
#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn taro_files_run_and_check() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "shapes.taro",
            "(local c (require :@taro/core))\n\
             (export-type Shape {:w number :h number})\n\
             (fn area [{: w : h}: Shape] -> number (* w h))\n\
             (fn total [shapes: [Shape]] -> number (c.sum (c.map area shapes)))\n\
             {: total}\n",
        ),
        (
            "main.luau",
            "--!strict\nlocal shapes = require('./shapes')\n\
             local square: shapes.Shape = {w = 3, h = 3}\n\
             print(shapes.total({square, {w = 0.5, h = 3000000000}}))\n",
        ),
        (
            "fails.taro",
            "(macro twice [x] `(do ,x ,x))\n(twice (print 1.5))\n\n(error \"no\")\n",
        ),
        (
            "wrong.taro",
            "(fn double [n: number] -> number\n  (* 2 n))\n(print (double \"x\"))\n",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    for (args, status, stdout, stderr) in [
        (&["main.luau"][..], 0, "1500000009\n", ""),
        (&["check", "main.luau"], 0, "", ""),
        (&["fails.taro"], 1, "1.5\n1.5\n", "fails.taro:4: no"),
        (
            &["check", "wrong.taro"],
            1,
            "",
            "wrong.taro:3:16: TypeError: Expected this to be 'number', but got 'string'",
        ),
    ] {
        let output = Command::new(fino())
            .args(args)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let errors = text(output.stderr);
        assert_eq!(output.status.code(), Some(status), "{args:?}: {errors}");
        assert_eq!(text(output.stdout), stdout, "{args:?}");
        assert!(errors.contains(stderr), "{args:?}: {errors}");
        assert_eq!(errors.is_empty(), stderr.is_empty(), "{args:?}: {errors}");
    }
}

/// Luau integers have 32 bits in mlua on this target. Larger whole numbers
/// come back as floats and must not lose anything.
#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn large_numbers_round_trip() {
    let (status, stdout, stderr) = run(
        r#"local json = require("@fino/json")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")
print(json.encode(json.decode("[2147483647,2147483648,9007199254740991,-2147483649,1.5]")))
print(json.decode(json.encode({1e22}))[1] == 1e22, json.encode({1e22}))
print(json.encode(toml.decode("a = 3000000000")), (string.gsub(toml.encode({a = 3000000000}), "\n", "")))
print(json.encode(yaml.decode("a: 3000000000")), (string.gsub(yaml.encode({a = 3000000000}), "\n", "")))
"#,
        "10",
    );
    assert_eq!((status, stderr.as_str()), (Some(0), ""));
    assert_eq!(
        stdout,
        "[2147483647,2147483648,9007199254740991,-2147483649,1.5]\n\
         true\t[1e+22]\n{\"a\":3000000000}\ta = 3000000000\n{\"a\":3000000000}\ta: 3000000000\n"
    );
}

#[test]
#[ignore = "needs the WebAssembly build and Node"]
fn a_script_cannot_take_more_than_its_share() {
    for (source, expected) in [
        ("while true do end", "evaluation deadline exceeded"),
        (
            "local function f() return 1 + f() end f()",
            "stack overflow",
        ),
        (
            "local t = {} while true do table.insert(t, string.rep('x', 1e6) .. #t) end",
            "not enough memory",
        ),
        (
            "local fs, ctx = require('@fino/fs'), ...\nlocal text = string.rep('x', 1e6)\n\
             for index = 1, 100 do fs.write(ctx, `{index}.txt`, text) end",
            "No space left on device",
        ),
        (
            "local fs, ctx = require('@fino/fs'), ...\n\
             for index = 1, 1e5 do fs.mkdir(ctx, `{index}`) end",
            "No space left on device",
        ),
    ] {
        let (status, _, stderr) = run(source, "20");
        assert_eq!(status, Some(1), "{source}: {stderr}");
        assert!(stderr.contains(expected), "{source}: {stderr}");
    }
    // Room that was given back can be used again.
    let (status, _, stderr) = run(
        "local fs, ctx = require('@fino/fs'), ...\nlocal text = string.rep('x', 1e6)\n\
         for _ = 1, 200 do fs.write(ctx, 'a.txt', text) end",
        "20",
    );
    assert_eq!((status, stderr.as_str()), (Some(0), ""));
}
