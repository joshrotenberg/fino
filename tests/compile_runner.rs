use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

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
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

struct Evaluated {
    values: mlua::MultiValue,
    _lua: mlua::Lua,
}

impl std::ops::Deref for Evaluated {
    type Target = mlua::MultiValue;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

fn lua_values(code: &[u8]) -> Evaluated {
    let lua = mlua::Lua::new();
    let values = lua.load(code).set_name("@generated.lua").eval().unwrap();
    Evaluated { values, _lua: lua }
}

#[test]
#[cfg(unix)]
fn file_stdin_inline_and_suffixes_emit_runnable_lua_without_executing() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".repl.fnl"), "(error :INIT_MUST_NOT_RUN)").unwrap();
    let source = "(macro twice [x] `(+ ,x ,x)) (values (twice 21) nil false \"café 🙂\")";
    for name in ["task.fnl", "task", "source.txt", "source.lua", "-task"] {
        std::fs::write(
            temp.path().join(name),
            format!("#!/usr/bin/env runner\n{source}"),
        )
        .unwrap();
        let args = if name.starts_with('-') {
            vec!["--compile", "--", name]
        } else {
            vec!["--compile", "--init", "missing-init", name, "--help"]
        };
        let out = run(temp.path(), &args, b"(error :NO_REPL)\n");
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert!(out.stdout.ends_with(b"\n"));
        let values = lua_values(&out.stdout);
        assert_eq!(values.len(), 4);
        assert_eq!(values[0], Value::Integer(42));
        assert_eq!(values[1], Value::Nil);
        assert_eq!(values[2], Value::Boolean(false));
        assert_eq!(values[3].as_string().unwrap().to_str().unwrap(), "café 🙂");
    }
    for args in [
        vec!["--compile", "-"],
        vec!["--compile", "-e", source],
        vec!["--compile", "--language", "fennel", "-e", source],
    ] {
        let out = run(
            temp.path(),
            &args,
            if args.last() == Some(&"-") {
                source.as_bytes()
            } else {
                b"unused program input"
            },
        );
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(lua_values(&out.stdout)[0], Value::Integer(42));
    }
    let source = "(io.open :CREATED :w) (print :NEVER) (io.read :a) (error :NEVER) (while true)";
    let out = run(temp.path(), &["--compile", "-e", source], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    mlua::Lua::new().load(&out.stdout).into_function().unwrap();
    assert!(!temp.path().join("CREATED").exists());
    assert!(!temp.path().join("state").exists());
    let out = run(temp.path(), &["--compile", "-e", ""], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert!(lua_values(&out.stdout).is_empty());
}

#[test]
#[cfg(unix)]
fn compiler_print_cannot_corrupt_artifact() {
    let temp = tempfile::tempdir().unwrap();
    // Lua macro modules use the compiler environment's native Lua print. Its C
    // stdout buffer must remain routed to stderr even as the process shuts down.
    std::fs::write(
        temp.path().join("noisy.lua"),
        r#"
print('MACRO_IMPORT')
return {answer = function() return 42 end}
"#,
    )
    .unwrap();
    std::fs::write(
        temp.path().join("task.fnl"),
        "(import-macros {:answer answer} :noisy) (eval-compiler (print :COMPILER_PRINT)) (answer)",
    )
    .unwrap();
    let out = run(temp.path(), &["--compile", "task.fnl"], b"");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(lua_values(&out.stdout)[0], Value::Integer(42));
    let messages = String::from_utf8(out.stderr).unwrap();
    for expected in ["MACRO_IMPORT", "COMPILER_PRINT"] {
        assert!(messages.contains(expected), "{messages}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains(expected));
    }
    let out = run(
        temp.path(),
        &[
            "--compile",
            "-e",
            "(eval-compiler (print :BEFORE_FAILURE)) (missing)",
        ],
        b"",
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "{out:?}");
    let messages = String::from_utf8(out.stderr).unwrap();
    assert!(
        messages.contains("BEFORE_FAILURE") && messages.contains("unknown identifier: missing"),
        "{messages}"
    );
}

#[test]
#[cfg(unix)]
fn diagnostics_and_mode_boundaries_never_emit_partial_lua() {
    let temp = tempfile::tempdir().unwrap();
    for (source, kind, location) in [
        ("#!/usr/bin/env runner\n(", "Parse", "<stdin>:2:2"),
        ("(local café 1)\n(+ café missing)", "Compile", "<stdin>:2:9"),
        ("(lua \"return )\")", "Compile", "<stdin>:1"),
    ] {
        let out = run(temp.path(), &["--compile", "-"], source.as_bytes());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(
            error.contains(&format!("{kind} error:")) && error.contains(location),
            "{error}"
        );
    }
    for args in [
        vec!["--compile"],
        vec!["--compile", "-e"],
        vec!["--compile", "--check", "-"],
        vec!["-i", "--compile", "-"],
        vec!["--compile", "--language", "lua", "-"],
        vec!["--compile", "missing.fnl"],
    ] {
        let out = run(temp.path(), &args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }
    let out = run(temp.path(), &["-e", "(print ...)", "--compile"], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"--compile\n");
    let out = run(
        temp.path(),
        &[
            "--compile",
            "-e",
            "42",
            "-i",
            "--check",
            "--language",
            "lua",
        ],
        b"",
    );
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(lua_values(&out.stdout)[0], Value::Integer(42));
}

#[test]
fn public_compiler_preserves_returns_args_globals_bytes_and_error_recovery() {
    let runtime = Runtime::new().unwrap();
    runtime.lua().globals().set("arg", "host-owned").unwrap();
    runtime.lua().globals().set("host-value", 40).unwrap();
    let source = b"(global exported 2) (values (+ host-value exported) nil false (. arg 0) ...)";
    let code = runtime.compile_source(source, "<source>").unwrap();
    assert_eq!(
        runtime.lua().globals().get::<String>("arg").unwrap(),
        "host-owned"
    );
    assert_eq!(
        runtime.lua().globals().get::<Value>("exported").unwrap(),
        Value::Nil
    );
    let args = ["one".to_owned(), "two words".to_owned()];
    let original = runtime
        .run_source(source, "<same-label>", ScriptLanguage::Fennel, &args)
        .unwrap();
    let compiled = runtime
        .run_source(&code, "<same-label>", ScriptLanguage::Lua, &args)
        .unwrap();
    assert!(
        original.iter().eq(compiled.iter()),
        "{original:?} != {compiled:?}"
    );
    assert_eq!(compiled.len(), 6);
    let error = runtime
        .compile_source(b"(missing)", "diagnostic.fnl")
        .unwrap_err();
    let report = error.downcast_ref::<DiagnosticError>().unwrap();
    assert_eq!(report.kind, "Compile");
    assert_eq!(
        report.diagnostic.location.as_ref().unwrap().filename,
        "diagnostic.fnl"
    );
    let code = runtime
        .compile_source(b"(values nil false)", "<after-error>")
        .unwrap();
    assert_eq!(lua_values(&code).len(), 2);
    // Raw Lua forms may contain non-UTF-8 bytes; compiler APIs never use a lossy
    // String conversion to transport emitted source.
    let code = runtime
        .compile_source(b"(lua \"\" \"'\xff'\")", "bytes.fnl")
        .unwrap();
    let values = lua_values(&code);
    assert_eq!(&*values[0].as_string().unwrap().as_bytes(), b"\xff");
}

#[test]
#[cfg(unix)]
fn sibling_macros_and_symlinks_compile_but_runtime_modules_are_not_bundled() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("café ;? project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("mac.fnlm"), "{:twice (fn [x] `(+ ,x ,x))}").unwrap();
    std::fs::write(project.join("dependency.lua"), "return {answer=2}").unwrap();
    let script = project.join("task");
    std::fs::write(
        &script,
        "(import-macros {:twice twice} :mac) (+ (twice 20) (. (require :dependency) :answer))",
    )
    .unwrap();
    let link = temp.path().join("linked");
    std::os::unix::fs::symlink(&script, &link).unwrap();
    let out = run(temp.path(), &["--compile", link.to_str().unwrap()], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let isolated = mlua::Lua::new();
    assert!(
        isolated.load(&out.stdout).eval::<Value>().is_err(),
        "dependency was silently bundled"
    );
    let compiled = project.join("task.lua");
    std::fs::write(&compiled, &out.stdout).unwrap();
    let runtime = Runtime::new().unwrap();
    assert_eq!(
        runtime.run_file(&compiled, &[]).unwrap()[0],
        Value::Integer(42)
    );
    let source = std::fs::read(&script).unwrap();
    let fresh = Runtime::new().unwrap();
    assert!(
        fresh
            .compile_source(&source, script.to_str().unwrap())
            .is_err(),
        "a label granted a file root"
    );
    assert!(!temp.path().join("dependency.lua").exists());
}

#[test]
fn compiler_roots_unwind_on_success_error_and_interruption() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("only_here.lua"), "return 42").unwrap();
    let file = temp.path().join("task.fnl");
    let runtime = Runtime::new().unwrap();
    let paths = || {
        runtime
            .lua()
            .load("local f=require('fennel'); return package.path, f.path, f['macro-path']")
            .eval::<(String, String, String)>()
            .unwrap()
    };
    let before = paths();
    for (source, fails) in [
        ("42", false),
        ("(missing)", true),
        ("(eval-compiler (error :FAILED))", true),
    ] {
        std::fs::write(&file, source).unwrap();
        assert_eq!(runtime.compile_file(&file).is_err(), fails);
        assert_eq!(paths(), before);
        let require: Function = runtime.lua().globals().get("require").unwrap();
        assert!(require.call::<Value>("only_here").is_err());
    }
    std::fs::write(&file, "(eval-compiler (while true))").unwrap();
    let interrupt = runtime.interrupt_handle();
    let worker = std::thread::spawn(move || {
        for _ in 0..1000 {
            if interrupt.request() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("compiler never became active");
    });
    let error = runtime.compile_file(&file).unwrap_err();
    worker.join().unwrap();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(paths(), before);
    let require: Function = runtime.lua().globals().get("require").unwrap();
    assert!(require.call::<Value>("only_here").is_err());
    runtime.compile_source(b"42", "<recovery>").unwrap();
}
