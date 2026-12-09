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
