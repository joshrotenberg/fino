use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(cwd: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .env("TERM", "dumb")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn piped_repl_keeps_locals_macros_and_recovers_from_errors() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        dir.path(),
        &["--no-init"],
        r#"(local multipliers [2 4 6])
(each [_ x (ipairs multipliers)] (print (* x 10)))
(+
 20
 22)
(macro twice [x] `(+ ,x ,x))
(twice 21)
(missing-host-function)
(error "expected-runtime-error")
(print "RECOVERED")
,help
,exit
(print "AFTER_EXIT")
"#,
    );
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stdout.contains("20\n40\n60"), "{stdout}");
    assert_eq!(stdout.lines().filter(|l| *l == "42").count(), 2);
    assert!(stdout.contains("RECOVERED"));
    assert!(stdout.contains("Welcome to Fennel."));
    assert!(!stdout.contains("AFTER_EXIT"));
    assert!(!stdout.contains('\x1b'));
    assert!(stderr.contains("Compile error:"), "{stderr}");
    assert!(stderr.contains("expected-runtime-error"), "{stderr}");
}

#[test]
fn startup_files_share_scope_and_run_in_documented_order() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::create_dir_all(config.join("fennel-repl")).unwrap();
    std::fs::write(config.join("fennel-repl/init.fnl"), "(local base 20)\n").unwrap();
    std::fs::write(
        dir.path().join(".repl.fnl"),
        "(fn twice [x] \"Double x.\" (* x 2))\n(macro answer [] `(+ base 22))\n",
    )
    .unwrap();
    let extra = dir.path().join("extra.fnl");
    std::fs::write(&extra, "(local extra (twice base))\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .env("XDG_CONFIG_HOME", &config)
        .args(["--init", extra.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(|mut c| {
            c.stdin
                .take()
                .unwrap()
                .write_all(b"(answer)\nextra\n(h twice)\n(v 1)\n,exit\n")
                .unwrap();
            c.wait_with_output().unwrap()
        })
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("42\n40\n"), "{stdout}");
    assert!(stdout.contains("(twice x)"), "{stdout}");
    assert!(
        stdout.ends_with("42\n"),
        "startup values must not occupy history: {stdout}"
    );
}

#[test]
fn startup_failure_is_named_and_does_not_enter_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let init = dir.path().join("bad.fnl");
    std::fs::write(&init, "(fn broken [x]\n").unwrap();
    let out = run(
        dir.path(),
        &["--no-init", "--init", init.to_str().unwrap()],
        "(print :SHOULD_NOT_RUN)\n",
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("bad.fnl"), "{stderr}");
    assert!(stderr.contains("incomplete"), "{stderr}");
    assert!(
        !String::from_utf8(out.stdout)
            .unwrap()
            .contains("SHOULD_NOT_RUN")
    );
}

#[test]
fn lua_and_fennel_scripts_share_modules_args_and_skip_repl_init() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".repl.fnl"),
        "(error \"startup-must-not-run\")",
    )
    .unwrap();
    std::fs::write(dir.path().join("tools.fnl"), "{:add (fn [a b] (+ a b))}").unwrap();
    std::fs::write(
        dir.path().join("run.fnl"),
        r#"#!/usr/bin/env fino
(local tools (require :tools))
(print (tools.add 20 22) (. arg 1) ...)
"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("run.lua"), "#!/usr/bin/env fino\nlocal tools = require('tools')\nprint(tools.add(20,22), arg[1], ...)\n").unwrap();
    for script in ["run.fnl", "run.lua"] {
        let out = run(dir.path(), &[script, "hello", "--help"], "");
        assert!(out.status.success(), "{script}: {out:?}");
        assert!(out.stderr.is_empty(), "{script}: {out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "42\thello\thello\t--help\n"
        );
    }
    std::fs::write(dir.path().join("fail.lua"), "error('script-failure')").unwrap();
    std::fs::write(dir.path().join("fail.fnl"), "(error \"script-failure\")").unwrap();
    for script in ["fail.lua", "fail.fnl"] {
        let out = run(dir.path(), &[script], "");
        assert!(!out.status.success());
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("script-failure")
        );
    }
}

#[test]
fn color_can_be_forced_and_incomplete_eof_does_not_loop() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        dir.path(),
        &["--no-init", "--color", "always"],
        "{:answer 42}\n",
    );
    assert!(out.status.success());
    assert!(out.stdout.contains(&0x1b));
    let out = run(dir.path(), &["--no-init"], "(+ 1\n");
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Parse error")
    );
}

#[test]
fn review_user_cancellation_text_is_reported_as_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        dir.path(),
        &["--no-init"],
        "(error \"input cancelled\" 0)\n42\n",
    );
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Runtime error: input cancelled")
    );
    assert!(String::from_utf8(out.stdout).unwrap().contains("42"));
}

#[test]
fn review_scripts_report_the_missing_path_and_accept_lua_byte_strings() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), &["missing-script.fnl"], "");
    assert!(!out.status.success());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("missing-script.fnl")
    );
    std::fs::write(dir.path().join("bytes.lua"), b"print('\xff')").unwrap();
    let out = run(dir.path(), &["bytes.lua"], "");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"\xff\n");
}

#[test]
fn review_startup_runtime_compile_missing_files_and_no_init_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let init = dir.path().join("bad.fnl");
    for source in ["(error :startup-failure)", "(unknown-startup-function)"] {
        std::fs::write(&init, source).unwrap();
        let out = run(
            dir.path(),
            &["--no-init", "--init", init.to_str().unwrap()],
            "",
        );
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains("bad.fnl"));
    }
    let out = run(dir.path(), &["--no-init", "--init", "missing-init.fnl"], "");
    assert!(!out.status.success());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("missing-init.fnl")
    );
    let config = dir.path().join("config");
    std::fs::create_dir_all(config.join("fennel-repl")).unwrap();
    std::fs::write(config.join("fennel-repl/init.fnl"), "(error :must-not-run)").unwrap();
    std::fs::write(dir.path().join(".repl.fnl"), "(error :must-not-run)").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .env("XDG_CONFIG_HOME", config)
        .arg("--no-init")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"42\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    assert_eq!(out.stdout, b"42\n");
}

#[test]
fn review_empty_xdg_config_uses_home_instead_of_a_cwd_relative_path() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("fennel-repl")).unwrap();
    std::fs::create_dir_all(dir.path().join(".config/fennel-repl")).unwrap();
    std::fs::write(
        dir.path().join("fennel-repl/init.fnl"),
        "(error :wrong-init)",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".config/fennel-repl/init.fnl"),
        "(local answer 42)",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"answer\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
}
