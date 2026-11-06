use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use fino::{DiagnosticError, Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

fn run(cwd: &Path, args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .env("TERM", "dumb")
        .env("PAGER", "\"malformed")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn success(out: Output, expected: &[u8]) {
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, expected);
}

#[test]
fn inline_and_stdin_run_whole_chunks_with_exact_arguments_and_no_startup() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".repl.fnl"), "(error :MUST_NOT_RUN)").unwrap();
    let source = "(local café 40) (print (+ café 2) (. arg 0) (. arg 1) ...)";
    success(
        run(
            dir.path(),
            &["--init", "missing.fnl", "-e", source, "two words", "--help"],
            b"",
        ),
        b"42\t<command>\ttwo words\ttwo words\t--help\n",
    );
    success(
        run(
            dir.path(),
            &["-", "two words", "--language", "lua"],
            source.as_bytes(),
        ),
        b"42\t<stdin>\ttwo words\ttwo words\t--language\tlua\n",
    );
    success(
        run(dir.path(), &["--", "-", "hi"], b"(print (. arg 1))"),
        b"hi\n",
    );
    for args in [
        vec!["-e", "(values nil false 42)"],
        vec!["-e", ""],
        vec!["-"],
    ] {
        success(run(dir.path(), &args, b""), b"");
    }
    success(
        run(
            dir.path(),
            &["-e", "(page {:answer 42}) (repl.emit :queued)"],
            b"",
        ),
        b"{:answer 42}\nqueued\n",
    );
}

#[test]
fn lua_source_selection_and_program_stdin_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    success(
        run(
            dir.path(),
            &[
                "--language",
                "lua",
                "-e",
                "io.write(io.read('*a')); print(arg[0], ...) ",
                "--help",
            ],
            b"\xffpayload\n",
        ),
        b"\xffpayload\n<command>\t--help\n",
    );
    success(
        run(dir.path(), &["-e", "(io.write (io.read :a))"], b"payload\n"),
        b"payload\n",
    );
    success(
        run(
            dir.path(),
            &["--language", "lua", "-", "hi"],
            b"print(arg[0], ...); return false, nil",
        ),
        b"<stdin>\thi\n",
    );
    success(
        run(dir.path(), &["--language", "lua", "-"], b"print('\xff')"),
        b"\xff\n",
    );
    success(run(dir.path(), &["-"], b"(print (io.read :a))"), b"\n");
    // File programs also retain stdin; - is special only as the selected source.
    std::fs::write(dir.path().join("read"), "(io.write (io.read :a))").unwrap();
    success(
        run(dir.path(), &["read", "-"], b"file input"),
        b"file input",
    );
}

#[test]
fn chunks_fail_nonzero_stop_execution_and_name_the_actual_source() {
    let dir = tempfile::tempdir().unwrap();
    for (args, source, label) in [
        (
            vec!["-"],
            "(print :BEFORE)\n(error :STOP)\n(print :AFTER)",
            "<stdin>",
        ),
        (
            vec!["--language", "lua", "-"],
            "print('BEFORE')\nerror('STOP')\nprint('AFTER')",
            "<stdin>",
        ),
    ] {
        let out = run(dir.path(), &args, source.as_bytes());
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(out.stdout, b"BEFORE\n");
        let diagnostic = String::from_utf8(out.stderr).unwrap();
        assert!(
            diagnostic.contains(&format!("{label}:2")) && diagnostic.contains("STOP"),
            "{diagnostic}"
        );
    }
    for (source, kind) in [
        ("(print :NEVER)\n(missing_function)", "Compile"),
        ("(print :NEVER)\n(", "Parse"),
    ] {
        let out = run(dir.path(), &["-e", source], b"");
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        let diagnostic = String::from_utf8(out.stderr).unwrap();
        assert!(
            diagnostic.contains("<command>:2") && diagnostic.contains(kind),
            "{diagnostic}"
        );
    }
    // No filename continues to select the original recovering, piped REPL.
    let out = run(
        dir.path(),
        &["--no-init"],
        b"(error :STOP)\n(print :RECOVERED)\n",
    );
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().contains("RECOVERED"));
}

#[test]
fn extensionless_and_explicit_language_files_preserve_shebang_lines_and_literal_paths() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["café tool", "-e", "-", ".tool"] {
        std::fs::write(
            dir.path().join(name),
            "#!/usr/bin/env fino\n(print (. arg 0) ...) ",
        )
        .unwrap();
    }
    success(
        run(dir.path(), &["café tool", "--help"], b""),
        "café tool\t--help\n".as_bytes(),
    );
    success(run(dir.path(), &["--", "-e", "hi"], b""), b"-e\thi\n");
    success(run(dir.path(), &["./-", "hi"], b""), b"./-\thi\n");
    success(run(dir.path(), &[".tool", "hi"], b""), b".tool\thi\n");
    std::fs::write(
        dir.path().join("lua-tool"),
        "#!/usr/bin/env -S fino --language lua\nprint(arg[0], ...)",
    )
    .unwrap();
    success(
        run(dir.path(), &["--language", "lua", "lua-tool", "hi"], b""),
        b"lua-tool\thi\n",
    );
    std::fs::write(dir.path().join("source.txt"), "print('LUA')").unwrap();
    success(
        run(dir.path(), &["--language", "lua", "source.txt"], b""),
        b"LUA\n",
    );
    assert_eq!(run(dir.path(), &["source.txt"], b"").status.code(), Some(1));
    for (name, args, source) in [
        ("bad", vec!["bad"], "#!/usr/bin/env fino\n(error :STOP)"),
        (
            "badlua",
            vec!["--language", "lua", "badlua"],
            "#!/usr/bin/env whatever\nerror('STOP')",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
        let out = run(dir.path(), &args, b"");
        assert_eq!(out.status.code(), Some(1));
        let diagnostic = String::from_utf8(out.stderr).unwrap();
        assert!(diagnostic.contains(&format!("{name}:2")), "{diagnostic}");
    }
}

#[test]
fn malformed_source_options_fail_without_starting_a_repl() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["-e"],
        vec!["--language"],
        vec!["--language", "other", "-"],
        vec!["--language", "lua"],
        vec!["--"],
    ] {
        let out = run(dir.path(), &args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(!out.stderr.is_empty());
    }
    let out = run(dir.path(), &["--help"], b"");
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    assert!(help.contains("-e CODE") && help.contains("--language") && help.contains("stdin"));
}

#[test]
fn embedded_source_returns_live_values_and_structured_errors_without_reading_input() {
    let runtime = Runtime::new().unwrap();
    let saved = runtime.lua().create_table_from([("value", 42)]).unwrap();
    runtime.lua().globals().set("saved", saved.clone()).unwrap();
    let args = vec!["hi".to_owned(), "--help".to_owned()];
    let result = runtime
        .run_source(
            b"(values nil false saved (. arg 0) ...)",
            "virtual.fnl",
            ScriptLanguage::Fennel,
            &args,
        )
        .unwrap();
    assert_eq!(result.len(), 6);
    assert_eq!(result[0], Value::Nil);
    assert_eq!(result[1], Value::Boolean(false));
    assert_eq!(result[2], Value::Table(saved.clone()));
    assert_eq!(
        result[3].as_string().unwrap().to_str().unwrap(),
        "virtual.fnl"
    );
    saved.set("value", 99).unwrap();
    assert_eq!(
        result[2].as_table().unwrap().get::<i64>("value").unwrap(),
        99
    );
    let returns = runtime
        .run_source(
            b"return nil, false, saved",
            "<lua-input>",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(returns.len(), 3);
    assert_eq!(returns[2], Value::Table(saved));
    let error = runtime
        .run_source(
            b"#!/usr/bin/env fino\n(error :failure)",
            "virtual-tool",
            ScriptLanguage::Fennel,
            &[],
        )
        .unwrap_err();
    let report = error.downcast_ref::<DiagnosticError>().unwrap();
    let location = report.diagnostic.location.as_ref().unwrap();
    assert_eq!((&*location.filename, location.line), ("virtual-tool", 2));
    assert_eq!(location.source_line.as_deref(), Some("(error :failure)"));
    let ok = runtime
        .run_source(b"return 42", "<recovery>", ScriptLanguage::Lua, &[])
        .unwrap();
    assert_eq!(ok[0], Value::Integer(42));
    let globals: Table = runtime.lua().globals().get("arg").unwrap();
    assert_eq!(globals.get::<String>(0).unwrap(), "<recovery>");
}

#[test]
fn source_execution_accepts_lua_bytes_and_obeys_cooperative_interrupt_boundaries() {
    let runtime = Runtime::new().unwrap();
    let result = runtime
        .run_source(b"return '\xff'", "bytes.lua", ScriptLanguage::Lua, &[])
        .unwrap();
    assert_eq!(&*result[0].as_string().unwrap().as_bytes(), b"\xff");
    let interrupt = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(interrupt.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    for (language, source) in [
        (ScriptLanguage::Lua, "stop(); while true do end"),
        (ScriptLanguage::Fennel, "(stop) (while true)"),
    ] {
        let error = runtime
            .run_source(source.as_bytes(), "<cancel>", language, &[])
            .unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        assert_eq!(
            runtime
                .run_source(b"42", "<next>", ScriptLanguage::Fennel, &[])
                .unwrap()[0],
            Value::Integer(42)
        );
    }
    assert!(!runtime.interrupt_handle().request());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-fennel.txt");
    std::fs::write(&file, "return false, nil").unwrap();
    let result = runtime
        .run_file_with_language(&file, ScriptLanguage::Lua, &[])
        .unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0], Value::Boolean(false));
}
