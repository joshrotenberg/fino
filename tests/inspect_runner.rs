use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(cwd: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["--no-history", "--color", "never"])
        .args(args)
        .env("TERM", "dumb")
        .env("HOME", cwd.join("home"))
        .env("XDG_CONFIG_HOME", cwd.join("config"))
        .env("XDG_STATE_HOME", cwd.join("state"))
        .env("PAGER", "\"malformed")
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

fn success(out: Output, expected: &str) {
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn returns_preserve_identity_closures_arity_and_result_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("task");
    std::fs::write(
        &file,
        r#"
(local private-value {:answer 40})
(macro private-macro [] 99)
(values private-value nil false (fn [] private-value.answer) nil)
"#,
    )
    .unwrap();
    success(
        run(
            dir.path(),
            &["--no-init", "-i", "task", "two words", "-i"],
            r#"
script-results.n
(v 1)
(= workspace (. script-results 1))
(set workspace.answer 42)
((. script-results 4))
(values (. script-results 2) (. script-results 3) (. script-results 5))
(values (. arg 0) (. arg 1) (. arg 2))
,exit
"#,
        ),
        "5\n5\ntrue\nnil\n42\nnil\tfalse\tnil\n\"task\"\t\"two words\"\t\"-i\"\n",
    );
    let out = run(
        dir.path(),
        &["--no-init", "-i", "task"],
        "private-value\n(private-macro)\n42\n,exit\n",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(
        error.contains("unknown identifier: private-value"),
        "{error}"
    );
    assert!(
        error.contains("unknown identifier: private-macro"),
        "{error}"
    );
}

#[test]
fn nil_false_and_zero_returns_are_valid_workspace_bindings() {
    let dir = tempfile::tempdir().unwrap();
    for (source, expected) in [
        ("(values)", "nil\t0\tnil\tnil\n"),
        ("(values nil false nil)", "nil\t3\tfalse\tnil\n"),
        ("(values false nil)", "false\t2\tnil\tnil\n"),
    ] {
        success(
            run(
                dir.path(),
                &["--no-init", "-i", "-e", source],
                "(values workspace script-results.n (. script-results 2) (. script-results 3))\n,exit\n",
            ),
            expected,
        );
    }
    // Lua returns enter the same Fennel frontend. Script output is drained before
    // its sink is replaced, and the returned strings are not printed implicitly.
    let out = run(
        dir.path(),
        &[
            "--no-init",
            "-i",
            "--language",
            "lua",
            "-e",
            "require('repl').emit('SCRIPT_OUTPUT'); return false, nil, 'third'",
        ],
        "(values workspace script-results.n (. script-results 3))\n(repl.emit :REPL_OUTPUT)\n,exit\n",
    );
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    // Queued output may precede or follow the blank zero-return rendering of
    // repl.emit; its script-stage output must already precede the first result.
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text.lines()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>(),
        ["SCRIPT_OUTPUT", "false\t3\t\"third\"", "REPL_OUTPUT"]
    );
}

#[test]
fn startup_observes_returns_after_script_and_can_add_session_tools() {
    let dir = tempfile::tempdir().unwrap();
    let init = dir.path().join("init.fnl");
    std::fs::write(
        &init,
        r#"
(assert (= workspace.answer 42))
(assert (= script-results.n 2))
(assert (= (. arg 1) "hi"))
(local (first second) (values workspace (. script-results 2)))
(local describe (fn [] (+ first.answer second)))
(print :STARTUP)
"#,
    )
    .unwrap();
    success(
        run(
            dir.path(),
            &[
                "--no-init",
                "--init",
                "init.fnl",
                "-i",
                "-e",
                "(print :SCRIPT) (values {:answer 42} 8)",
                "hi",
            ],
            "(describe)\n(v 1)\n,exit\n",
        ),
        "SCRIPT\nSTARTUP\n50\n50\n",
    );
    // Project startup runs too unless --no-init was selected.
    std::fs::write(dir.path().join(".repl.fnl"), "(print workspace)").unwrap();
    success(run(dir.path(), &["-i", "-e", "42"], ",exit\n"), "42\n");
    success(
        run(dir.path(), &["--no-init", "-i", "-e", "42"], ",exit\n"),
        "",
    );
    // A subsequent startup failure still reports its filename and exits, after
    // retaining the script's visible effects rather than rerunning the script.
    std::fs::write(&init, "(error :STARTUP_STOP)").unwrap();
    let out = run(
        dir.path(),
        &[
            "--no-init",
            "--init",
            "init.fnl",
            "-i",
            "-e",
            "(print :SCRIPT) 42",
        ],
        "(print :NEVER)\n",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"SCRIPT\n");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(
        error.contains("init.fnl") && error.contains("STARTUP_STOP"),
        "{error}"
    );
}

#[test]
fn script_failures_do_not_start_repl_and_options_stop_at_source() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".repl.fnl"), "(print :INIT_MUST_NOT_RUN)").unwrap();
    for source in ["(error :STOP)", "(missing_function)", "("] {
        let out = run(dir.path(), &["-i", "-e", source], "(print :NEVER)\n");
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(String::from_utf8(out.stderr).unwrap().contains("<command>"));
    }
    success(
        run(dir.path(), &["-e", "(print ...)", "-i"], "(print :NEVER)\n"),
        "-i\n",
    );
    success(run(dir.path(), &["--no-init", "-i"], "42\n,exit\n"), "42\n");
    // Piped stdin source consumes EOF; there are no remaining commands for the
    // following noninteractive session, so successful handoff exits quietly.
    success(
        run(dir.path(), &["--no-init", "-i", "-"], "(values nil false)"),
        "",
    );
}

#[test]
fn file_modules_survive_as_live_returns_but_the_lookup_root_still_unwinds() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("helper.fnl"), "{:answer 42}").unwrap();
    std::fs::write(project.join("late.fnl"), "{:answer 99}").unwrap();
    std::fs::write(project.join("task.fnl"), "(require :helper)").unwrap();
    success(
        run(
            dir.path(),
            &["--no-init", "-i", "project/task.fnl"],
            "workspace.answer\n(= workspace (require :helper))\n(local ok (pcall require :late))\nok\n,exit\n",
        ),
        "42\ntrue\nnil\nfalse\n",
    );
}

#[test]
fn native_return_handoff() {
    // A subprocess gives the public terminal API real redirected stdin without
    // changing the test runner's process-wide descriptors or global environment.
    if std::env::var_os("FENNEL_TEST_NATIVE_HANDOFF").is_some() {
        use fino::{ObjectMember, ObjectType, ReplObject, Runtime, ScriptLanguage, terminal};
        use mlua::{Lua, UserData, UserDataMethods, Value};

        struct Counter(i64);
        impl UserData for Counter {
            fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
                methods.add_method_mut("increment", |_, this, amount: i64| {
                    this.0 += amount;
                    Ok(this.0)
                });
            }
        }
        impl ReplObject for Counter {
            const TYPE: ObjectType = ObjectType {
                name: "ReturnedCounter",
                doc: "Live returned Rust object.",
                members: &[ObjectMember::method(
                    "increment",
                    &["amount"],
                    "Add to the host counter.",
                )],
            };

            fn inspect(&self, lua: &Lua) -> mlua::Result<Value> {
                Ok(Value::Table(lua.create_table_from([("value", self.0)])?))
            }
        }
        let runtime = Runtime::new().unwrap();
        let counter = runtime.create_object(Counter(40)).unwrap();
        runtime
            .lua()
            .globals()
            .set("counter", counter.clone())
            .unwrap();
        let values = runtime
            .run_source(
                b"(values counter nil false)",
                "<host-script>",
                ScriptLanguage::Fennel,
                &[],
            )
            .unwrap();
        terminal::run_with_results(
            &runtime,
            terminal::Options {
                no_init: true,
                no_history: true,
                color: terminal::Color::Never,
                ..Default::default()
            },
            &values,
        )
        .unwrap();
        assert_eq!(counter.borrow::<Counter>().unwrap().0, 42);
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "native_return_handoff", "--nocapture"])
        .env("FENNEL_TEST_NATIVE_HANDOFF", "1")
        .env("TERM", "dumb")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"(assert (= workspace (. script-results 1)))\n(workspace:increment 2)\n(h workspace :increment)\n(i workspace)\n(assert (= script-results.n 3))\n,exit\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("Add to the host counter.") && text.contains(":value 42"),
        "{text}"
    );
}
