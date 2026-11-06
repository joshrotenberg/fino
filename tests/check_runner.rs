use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fino::{DiagnosticError, Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Value};

fn run(cwd: &Path, args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .current_dir(cwd)
        .env("HOME", cwd.join("home"))
        .env("XDG_CONFIG_HOME", cwd.join("config"))
        .env("XDG_STATE_HOME", cwd.join("state"))
        .env("TERM", "dumb")
        .env("PAGER", "\"malformed")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn quiet_success(out: Output) {
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
}

#[test]
fn all_source_modes_compile_without_running_body_startup_or_runtime_imports() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join(".repl.fnl"), "(print :INIT_MUST_NOT_RUN)").unwrap();
    std::fs::write(root.join("dependency.fnl"), "(missing_dependency_name)").unwrap();
    let fennel = "(local dep (require :dependency)) (io.open :CREATED :w) (print :NEVER) (error :NEVER) (while true) (values (. arg 0) ...)";
    let lua = "require('missing_dependency'); io.open('CREATED', 'w'); print('NEVER'); error('NEVER'); while true do end";
    for (name, language, source) in [("task", "fennel", fennel), ("task.lua", "lua", lua)] {
        std::fs::write(root.join(name), format!("#!/usr/bin/env runner\n{source}")).unwrap();
        quiet_success(run(
            root,
            &["--check", "--init", "missing-init", name, "--help"],
            b"(error :NO_REPL)\n",
        ));
        quiet_success(run(
            root,
            &["--check", "--language", language, "-e", source],
            b"unused program input",
        ));
        quiet_success(run(
            root,
            &["--check", "--language", language, "-"],
            source.as_bytes(),
        ));
    }
    assert!(!root.join("CREATED").exists());
    assert!(!root.join("state").exists());
    quiet_success(run(root, &["--check", "-e", ""], b""));
    quiet_success(run(root, &["--check", "-"], b""));
}

#[test]
fn diagnostics_keep_phase_source_line_unicode_and_shebang_coordinates() {
    let temp = tempfile::tempdir().unwrap();
    for (args, source, kind, label, line) in [
        (
            vec!["--check", "-"],
            "(print :NEVER)\n(",
            "Parse",
            "<stdin>",
            2,
        ),
        (
            vec!["--check", "-e", "(local café 1)\n(+ café missing)"],
            "",
            "Compile",
            "<command>",
            2,
        ),
        (
            vec!["--check", "--language", "lua", "-"],
            "#!/usr/bin/env runner\nreturn )",
            "Parse",
            "<stdin>",
            2,
        ),
        (
            vec!["--check", "-e", "(lua \"return )\")"],
            "",
            "Compile",
            "<command>",
            1,
        ),
    ] {
        let out = run(temp.path(), &args, source.as_bytes());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(
            error.contains(&format!("{kind} error:")) && error.contains(&format!("{label}:{line}")),
            "{error}"
        );
        if kind == "Compile" && line == 2 {
            assert!(
                error.contains("<command>:2:9") && error.contains("(+ café missing)"),
                "{error}"
            );
        }
    }
    std::fs::write(
        temp.path().join("bad.fnl"),
        "#!/usr/bin/env runner\n(missing)",
    )
    .unwrap();
    let out = run(temp.path(), &["--check", "bad.fnl"], b"");
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("bad.fnl:2:2")
    );
    let out = run(temp.path(), &["--check", "missing.fnl"], b"");
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("script missing.fnl:")
    );
}

#[test]
fn check_options_require_source_reject_inspection_and_stop_at_source() {
    let temp = tempfile::tempdir().unwrap();
    for args in [
        vec!["--check"],
        vec!["--check", "-i", "-"],
        vec!["-i", "--check", "-e", "42"],
        vec!["--check", "-e"],
        vec!["--check", "--language", "bad", "-e", "42"],
    ] {
        let out = run(temp.path(), &args, b"(error :NEVER)");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }
    let out = run(temp.path(), &["-e", "(print ...)", "--check"], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"--check\n");
    // After source selection, -i is argv, not an inspection conflict.
    quiet_success(run(temp.path(), &["--check", "-e", "42", "-i"], b""));
    std::fs::write(temp.path().join("-task"), "(error :NEVER)").unwrap();
    quiet_success(run(temp.path(), &["--check", "--", "-task"], b""));
    std::fs::write(temp.path().join("source.txt"), "error('NEVER')").unwrap();
    quiet_success(run(
        temp.path(),
        &["--check", "--language", "lua", "source.txt"],
        b"",
    ));
    assert_eq!(
        run(temp.path(), &["--check", "source.txt"], b"")
            .status
            .code(),
        Some(1)
    );
    quiet_success(run(
        temp.path(),
        &["--check", "--language", "lua", "-"],
        b"return '\xff'",
    ));
}

#[test]
fn embedded_check_accepts_host_bindings_without_calling_or_exporting_them() {
    let runtime = Runtime::new().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let callback = runtime
        .lua()
        .create_function({
            let calls = Arc::clone(&calls);
            move |_, ()| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        })
        .unwrap();
    runtime.lua().globals().set("host-call", callback).unwrap();
    runtime
        .lua()
        .globals()
        .set("arg", "existing host arg")
        .unwrap();
    runtime
        .check_source(
            b"(host-call) (global exported 42) (print (. arg 0) ...)",
            "virtual.fnl",
            ScriptLanguage::Fennel,
        )
        .unwrap();
    runtime
        .check_source(
            b"_G['host-call'](); exported=42; error('never')",
            "virtual.lua",
            ScriptLanguage::Lua,
        )
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        runtime.lua().globals().get::<Value>("exported").unwrap(),
        Value::Nil
    );
    assert_eq!(
        runtime.lua().globals().get::<String>("arg").unwrap(),
        "existing host arg"
    );
    let error = runtime
        .check_source(b"(+ 1 missing)", "virtual.fnl", ScriptLanguage::Fennel)
        .unwrap_err();
    let report = error.downcast_ref::<DiagnosticError>().unwrap();
    assert_eq!(report.kind, "Compile");
    assert_eq!(
        report.diagnostic.location.as_ref().unwrap().filename,
        "virtual.fnl"
    );
    let error = runtime
        .check_source(
            b"local x=1\nreturn )",
            "part:99:tool.lua",
            ScriptLanguage::Lua,
        )
        .unwrap_err();
    let report = error.downcast_ref::<DiagnosticError>().unwrap();
    let location = report.diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (location.filename.as_str(), location.line),
        ("part:99:tool.lua", 2)
    );
    // A failed check leaves the VM usable and script-private macros unexported.
    runtime
        .check_source(
            b"(macro private-check [] 42) (private-check)",
            "<macro>",
            ScriptLanguage::Fennel,
        )
        .unwrap();
    assert!(
        runtime
            .check_source(b"(private-check)", "<next>", ScriptLanguage::Fennel)
            .is_err()
    );
    assert_eq!(
        runtime
            .run_source(b"42", "<run>", ScriptLanguage::Fennel, &[])
            .unwrap()[0],
        Value::Integer(42)
    );
}

#[test]
fn sibling_macros_compile_from_foreign_cwd_with_honest_compile_time_effects() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("café ;? project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(
        project.join("mac.fnlm"),
        "(print :MACRO_IMPORT) {:twice (fn [x] `(+ ,x ,x))}",
    )
    .unwrap();
    let script = project.join("task");
    std::fs::write(&script, "(import-macros {:twice twice} :mac)\n(eval-compiler (print :COMPILE_TIME))\n(print (twice 21)) (while true)").unwrap();
    let out = run(temp.path(), &["--check", script.to_str().unwrap()], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"MACRO_IMPORT\nCOMPILE_TIME\n");
    std::fs::write(project.join("bad.fnlm"), "(error :BROKEN_MACRO)").unwrap();
    std::fs::write(&script, "(import-macros {:bad bad} :bad) (print :NEVER)").unwrap();
    let out = run(temp.path(), &["--check", script.to_str().unwrap()], b"");
    assert_eq!(out.status.code(), Some(1));
    let error = String::from_utf8(out.stderr).unwrap();
    // Fennel reports macro-load failures at the import invocation with its cause.
    assert!(
        error.contains("BROKEN_MACRO") && error.contains("project/task:1:1"),
        "{error}"
    );
    // The same script file root is used through a symlink, not its launch path.
    #[cfg(unix)]
    {
        std::fs::write(&script, "(import-macros {:twice twice} :mac) (twice 21)").unwrap();
        let link = temp.path().join("linked");
        std::os::unix::fs::symlink(&script, &link).unwrap();
        let out = run(temp.path(), &["--check", link.to_str().unwrap()], b"");
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, b"MACRO_IMPORT\n");
    }
}

#[test]
fn check_roots_unwind_after_success_errors_and_compile_time_interruption() {
    let temp = tempfile::tempdir().unwrap();
    let script = temp.path().join("task.fnl");
    std::fs::write(temp.path().join("only_check.lua"), "return 42").unwrap();
    let runtime = Runtime::new().unwrap();
    let paths = || {
        runtime
            .lua()
            .load("local f=require('fennel'); return package.path, f.path, f['macro-path']")
            .eval::<(String, String, String)>()
            .unwrap()
    };
    let before = paths();
    for source in ["42", "(missing)", "(", "(eval-compiler (error :BROKEN))"] {
        std::fs::write(&script, source).unwrap();
        let _ = runtime.check_file(&script);
        assert_eq!(paths(), before);
        let require: Function = runtime.lua().globals().get("require").unwrap();
        assert!(require.call::<Value>("only_check").is_err());
    }
    std::fs::write(&script, "(eval-compiler (while true))").unwrap();
    let interrupt = runtime.interrupt_handle();
    let worker = std::thread::spawn(move || {
        for _ in 0..1000 {
            if interrupt.request() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("check never became active");
    });
    let error = runtime.check_file(&script).unwrap_err();
    worker.join().unwrap();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(paths(), before);
    let require: Function = runtime.lua().globals().get("require").unwrap();
    assert!(require.call::<Value>("only_check").is_err());
    runtime
        .check_source(b"42", "<after-cancel>", ScriptLanguage::Fennel)
        .unwrap();
    // Filename-looking source labels do not establish file roots for checking.
    std::fs::write(
        temp.path().join("not_loaded.fnlm"),
        "{:twice (fn [x] `(+ ,x ,x))}",
    )
    .unwrap();
    assert!(
        runtime
            .check_source(
                b"(import-macros {:twice twice} :not_loaded)",
                script.to_str().unwrap(),
                ScriptLanguage::Fennel
            )
            .is_err()
    );
}
