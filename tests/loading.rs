use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use fino::{DiagnosticError, Event, Runtime, Session, Submission};
use mlua::{Function, Table, Value};

fn submit(session: &Session, source: &str) -> Vec<Event> {
    let source = format!("{source}\n");
    let mut event = session.advance(Submission::Source(&source)).unwrap();
    let mut events = Vec::new();
    loop {
        match event {
            Event::Read { depth: 0 } => return events,
            Event::Read { .. } | Event::Finished => panic!("unexpected {event:?}"),
            _ => events.push(event),
        }
        event = session.advance(Submission::Continue).unwrap();
    }
}

fn values(session: &Session, source: &str) -> String {
    submit(session, source)
        .into_iter()
        .map(|event| match event {
            Event::Values(values) => values.join("\t"),
            other => panic!("unexpected {other:?}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn configured(path: &Path) -> Runtime {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("fixture-root", path.to_str().unwrap())
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        package.path = _G['fixture-root'] .. '/?.lua;' .. package.path
        require('fennel').path = _G['fixture-root'] .. '/?.fnl;' .. require('fennel').path
    "#,
        )
        .exec()
        .unwrap();
    runtime
}

#[test]
fn module_reloads_refresh_values_completion_and_docs_without_mutating_old_aliases() {
    let dir = tempfile::tempdir().unwrap();
    for (language, first, second) in [
        (
            "fnl",
            r#"{:old (fn [] "Old docs." 1)}"#,
            r#"{:fresh (fn [] "New docs." 2)}"#,
        ),
        (
            "lua",
            r#"return {old=require('repl').doc(function() return 1 end,{doc='Old docs.'})}"#,
            r#"return {fresh=require('repl').doc(function() return 2 end,{doc='New docs.'})}"#,
        ),
    ] {
        let module = dir.path().join(format!("tools.{language}"));
        std::fs::write(&module, first).unwrap();
        let runtime = configured(dir.path());
        let session = runtime.session().unwrap();
        session.advance(Submission::Continue).unwrap();
        values(
            &session,
            "(local old (require :tools)) (local old-fn old.old)",
        );
        let old_doc = values(&session, "(h old-fn)");
        assert!(old_doc.contains("Old docs."), "{language}: {old_doc}");
        values(&session, "old");
        let retained = session.next_result().unwrap() - 1;
        std::fs::write(&module, second).unwrap();
        assert_eq!(values(&session, "(old.old)"), "1");
        values(&session, "(local new (repl.reload :tools))");
        assert_eq!(
            values(&session, "(new.fresh) (old-fn) (= old (require :tools))"),
            "2\n1\nfalse"
        );
        assert!(values(&session, "(h new.fresh)").contains("New docs."));
        assert!(values(&session, "(h old-fn)").contains("Old docs."));
        assert_eq!(values(&session, &format!("(= old (v {retained}))")), "true");
        assert_eq!(session.complete("new.", "new.").unwrap(), ["new.fresh"]);
        assert_eq!(session.complete("old.", "old.").unwrap(), ["old.old"]);
        let next = session.next_result().unwrap();
        assert!(values(&session, ",reload tools").contains("existing references unchanged"));
        assert_eq!(
            session.next_result().unwrap(),
            next,
            "comma command must not occupy result history"
        );
        assert_eq!(values(&session, "(= new (require :tools))"), "false");
        assert_eq!(values(&session, "(old.old) (new.fresh)"), "1\n2");
    }
}

#[test]
fn failed_reloads_restore_cache_bindings_but_keep_other_effects_and_source_details() {
    let dir = tempfile::tempdir().unwrap();
    for (language, good, bad, line) in [
        (
            "lua",
            "return {answer=42}",
            "_G.reload_effect = 7\nlocal function fail()\n error('reload-broke')\nend\nfail()",
            3,
        ),
        (
            "fnl",
            "{:answer 42}",
            "(global reload_effect 7)\n(fn fail []\n (error :reload-broke))\n(fail)",
            3,
        ),
    ] {
        let module = dir.path().join(format!("reloadable.{language}"));
        std::fs::write(&module, good).unwrap();
        let runtime = configured(dir.path());
        let session = runtime.session().unwrap();
        session.advance(Submission::Continue).unwrap();
        values(&session, "(local old (require :reloadable))");
        std::fs::write(&module, bad).unwrap();
        for expression in ["(repl.reload :reloadable)", ",reload reloadable"] {
            let events = submit(&session, expression);
            assert!(
                matches!(events.as_slice(), [Event::Error {message,diagnostic,..}] if message.contains("reload-broke") && diagnostic.location.as_ref().is_some_and(|loc| loc.filename == module.to_str().unwrap() && loc.line == line)),
                "{language}: {events:?}"
            );
            assert_eq!(
                values(&session, "(= old (require :reloadable)) _G.reload_effect"),
                "true\n7"
            );
        }
        std::fs::write(&module, "(").unwrap();
        assert!(matches!(
            submit(&session, "(repl.reload :reloadable)").as_slice(),
            [Event::Error { .. }]
        ));
        assert_eq!(values(&session, "(= old (require :reloadable))"), "true");
        std::fs::write(&module, good).unwrap();
        values(&session, "(local repaired (repl.reload :reloadable))");
        assert_eq!(
            values(&session, "repaired.answer (= old repaired)"),
            "42\nfalse"
        );
        std::fs::remove_file(module).unwrap();
    }
}

#[test]
fn reload_guards_extensions_support_modules_and_cleans_up_after_interruption() {
    let runtime = Runtime::new().unwrap();
    let interrupt = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "cancel-now",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    interrupt.request();
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    runtime.lua().load(r#"
        package.preload.toolkit = function()
          return {name='toolkit', exports={tool=function() return 42 end}, docs={tool={doc='Installed docs.'}}}
        end
        package.preload.mutating = function() _G['cancel-now'](); while true do end end
        package.loaded.mutating = false
    "#).exec().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(&session, "(repl.use (require :toolkit)) (local old tool)");
    for command in ["(repl.reload :toolkit)", ",reload toolkit"] {
        assert!(
            matches!(submit(&session, command).as_slice(), [Event::Error {message,..}] if message.contains("registered extension") && message.contains("unsupported"))
        );
    }
    assert_eq!(values(&session, "(tool) (= old tool)"), "42\ntrue");
    assert!(values(&session, "(h tool)").contains("Installed docs."));
    for name in ["repl", "repl.diagnostics", "fennel", "fennel.parser"] {
        assert!(
            matches!(submit(&session, &format!("(repl.reload :{name})")).as_slice(), [Event::Error {message,..}] if message.contains("support modules"))
        );
    }
    for command in ["(repl.reload :mutating)", ",reload mutating"] {
        let events = submit(&session, command);
        assert!(
            matches!(events.as_slice(), [Event::Error {kind,..}] if kind == "Interrupted"),
            "{command}: {events:?}"
        );
        assert_eq!(values(&session, "(. package.loaded :mutating)"), "false");
    }
    runtime
        .lua()
        .load("package.preload.mutating = function() return 42 end")
        .exec()
        .unwrap();
    assert_eq!(values(&session, "(repl.reload :mutating) (tool)"), "42\n42");
}

#[test]
fn file_and_module_effects_refresh_new_global_bindings_even_after_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("globals.lua");
    std::fs::write(
        &path,
        "_G.new_tool = require('repl').doc(function() return 42 end,{doc='A fresh tool.'})",
    )
    .unwrap();
    let runtime = configured(dir.path());
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(
        &session,
        &format!("(repl.load_file {:?})", path.to_str().unwrap()),
    );
    assert_eq!(values(&session, "(new_tool)"), "42");
    assert!(values(&session, "(h new_tool)").contains("A fresh tool."));
    assert!(
        session
            .complete("new_t", "new_t")
            .unwrap()
            .contains(&"new_tool".into())
    );
    std::fs::write(
        &path,
        "_G.partial_tool = function() return 7 end; error('partial-tool')",
    )
    .unwrap();
    assert!(
        matches!(submit(&session, "(repl.reload :globals)").as_slice(), [Event::Error {message,..}] if message.contains("partial-tool"))
    );
    assert_eq!(values(&session, "(partial_tool) (new_tool)"), "7\n42");
}

#[test]
fn reload_handles_missing_false_function_and_recursive_modules() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        package.preload.once = function() _G.loads = (_G.loads or 0) + 1; return _G.loads end
        package.preload.falsy = function() error('failed false') end
        package.loaded.falsy = false
        package.preload.recursive = function() return require('repl').reload('recursive') end
        package.preload.func = function() return function() return 42 end end
        package.loaded.func = function() return 1 end
    "#,
        )
        .exec()
        .unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    assert_eq!(
        values(&session, "(repl.reload :once) _G.loads"),
        "1\n1",
        "fresh reload must not run module twice"
    );
    for (name, expected) in [
        ("falsy", "false"),
        ("recursive", "nil"),
        ("not-found", "nil"),
    ] {
        assert!(matches!(
            submit(&session, &format!("(repl.reload :{name})")).as_slice(),
            [Event::Error { .. }]
        ));
        assert_eq!(
            values(&session, &format!("(. package.loaded :{name})")),
            expected
        );
    }
    values(
        &session,
        "(local old (. package.loaded :func)) (local new (repl.reload :func))",
    );
    assert_eq!(values(&session, "(old) (new)"), "1\n42");
}

#[test]
fn file_helpers_preserve_arity_chunk_scope_globals_args_and_structured_errors() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = configured(dir.path());
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    let load: Function = repl.get("load_file").unwrap();
    let arg = runtime.lua().create_table().unwrap();
    arg.set(0, "host-original").unwrap();
    runtime.lua().globals().set("arg", arg.clone()).unwrap();
    for (name, source) in [
        (
            "tools.lua",
            "#!/usr/bin/env unused\nlocal private=3; _G.shared_file=42; return nil, false, 42",
        ),
        (
            "tools.fnl",
            "#!/usr/bin/env unused\n(local private 3) (global shared_file 42) (values nil false 42)",
        ),
    ] {
        runtime.lua().globals().set("arg", arg.clone()).unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        for _ in 0..2 {
            let result: mlua::MultiValue = load.call(path.to_str().unwrap()).unwrap();
            assert!(matches!(
                result.into_iter().collect::<Vec<_>>().as_slice(),
                [Value::Nil, Value::Boolean(false), Value::Integer(42)]
            ));
        }
        assert_eq!(
            runtime.lua().globals().get::<i64>("shared_file").unwrap(),
            42
        );
        assert!(
            runtime
                .lua()
                .globals()
                .get::<Value>("private")
                .unwrap()
                .is_nil()
        );
        assert_eq!(
            runtime
                .lua()
                .globals()
                .get::<Table>("arg")
                .unwrap()
                .to_pointer(),
            arg.to_pointer()
        );
        std::fs::write(
            &path,
            if name.ends_with("lua") {
                "_G.shared_file=99\nerror('file-broke')"
            } else {
                "(global shared_file 99)\n(error :file-broke)"
            },
        )
        .unwrap();
        // Error forwarding also works through an outer Lua script, without losing the file's location.
        let outer = dir.path().join("outer.lua");
        std::fs::write(
            &outer,
            format!("require('repl').load_file({:?})", path.to_str().unwrap()),
        )
        .unwrap();
        let error = runtime.run_file(&outer, &[]).unwrap_err();
        let report = error.downcast_ref::<DiagnosticError>().unwrap();
        let location = report.diagnostic.location.as_ref().unwrap();
        assert_eq!(location.filename, path.to_str().unwrap());
        assert_eq!(location.line, 2);
        assert!(report.message.contains("file-broke"));
        assert_eq!(
            runtime.lua().globals().get::<i64>("shared_file").unwrap(),
            99
        );
    }
}

#[test]
fn terminal_load_supports_live_startup_scope_and_recovers_from_file_errors_when_piped() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".repl.fnl"),
        "(local base 21)\n(macro twice [x] `(+ ,x ,x))\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("partial.fnl"),
        "(local retained 42)\n(error :partial-broke)\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("incomplete.fnl"),
        "(local should-not-exist 5)\n(+\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["--no-init", "--no-history"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b",load\n(twice base)\n,load partial.fnl\nretained\n,load incomplete.fnl\n(+ 20 22)\n,load missing.fnl\n,load script.lua\n42\n,exit\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        stdout.lines().filter(|line| *line == "42").count(),
        4,
        "{stdout}"
    );
    assert!(stderr.contains("partial.fnl:2"), "{stderr}");
    assert!(
        stderr.contains("incomplete file; nothing submitted"),
        "{stderr}"
    );
    assert!(stderr.contains("missing.fnl"), "{stderr}");
    assert!(stderr.contains("repl.load_file handles .lua"), "{stderr}");
    assert!(!stdout.contains('\x1b'));
}
