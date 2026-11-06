use std::path::Path;

use fino::{Event, Runtime, Session, Submission};
use mlua::{Function, Table};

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
        require('fennel').path = _G['fixture-root'] .. '/?.fnl;' .. require('fennel').path
        package.path = _G['fixture-root'] .. '/?.lua;' .. package.path
    "#,
        )
        .exec()
        .unwrap();
    runtime
}

#[test]
fn recent_definitions_aliases_unicode_and_raw_find_share_the_retained_source() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(
        &session,
        "; intro\n(fn café [x]\n  \"Unicode doubling.\"\n  (* x 2))\n(local alias café)",
    );
    let source = values(&session, "(s alias)");
    assert!(source.starts_with("<repl:1>:2\n"), "{source}");
    assert!(source.contains("2 | (fn café [x]"), "{source}");
    assert!(source.contains("(* x 2)"), "{source}");
    let next = session.next_result().unwrap();
    let found = values(&session, ",find café");
    assert_eq!(found, source);
    assert_eq!(session.next_result().unwrap(), next);
    assert!(values(&session, "(repl.search :doubling)").contains("alias [function]"));
    assert!(values(&session, "(repl.search :café)").contains("café [function]"));
    values(&session, "(local box {:saved alias}) (fn café [x] (+ x 1))");
    assert_eq!(values(&session, ",find box.saved"), source);
    assert!(values(&session, "(s café)").contains("(+ x 1)"));
    assert_eq!(values(&session, "(alias 21)"), "42");
    assert!(
        runtime
            .lua()
            .globals()
            .get::<mlua::Value>("debug")
            .unwrap()
            .is_nil()
    );
}

#[test]
fn file_snapshots_keep_old_fennel_functions_and_diagnostics_correct_after_reload_or_delete() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tools.fnl");
    std::fs::write(
        &file,
        "{:run (fn []\n  \"First version.\"\n  (error :original-cause))}",
    )
    .unwrap();
    let runtime = configured(dir.path());
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(&session, "(local old (require :tools))");
    let old_source = values(&session, "(s old.run)");
    assert!(old_source.contains("original-cause"), "{old_source}");
    assert!(
        old_source.starts_with(&format!("{}:1", file.display())),
        "{old_source}"
    );
    std::fs::write(
        &file,
        "; moved\n\n{:run (fn []\n  \"Second version.\"\n  42)}",
    )
    .unwrap();
    values(&session, "(local new (repl.reload :tools))");
    assert!(values(&session, "(s new.run)").contains("Second version."));
    assert_eq!(values(&session, "(s old.run)"), old_source);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(values(&session, "(s old.run)"), old_source);
    assert_eq!(values(&session, "(new.run)"), "42");
    let events = submit(&session, "(old.run)");
    assert!(
        matches!(events.as_slice(), [Event::Error{message,diagnostic,..}] if message.contains("original-cause") && diagnostic.location.as_ref().is_some_and(|loc| loc.line == 3 && loc.source_line.as_deref() == Some("  (error :original-cause))}"))),
        "{events:?}"
    );
}

#[test]
fn lua_chunks_are_snapshotted_and_untracked_lua_files_return_only_their_location() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = configured(dir.path());
    let lua = runtime.lua();
    let helper: Table = lua.globals().get("repl").unwrap();
    let info: Function = helper.get("source_info").unwrap();
    let file = dir.path().join("script.lua");
    std::fs::write(&file, "return function(x)\n  return x * 2\nend").unwrap();
    let result = runtime.run_file(&file, &[]).unwrap();
    let function: Function = match &result[0] {
        mlua::Value::Function(function) => function.clone(),
        value => panic!("{value:?}"),
    };
    let original: Table = info.call(function.clone()).unwrap();
    assert_eq!(original.get::<String>("status").unwrap(), "available");
    assert!(
        original
            .get::<String>("excerpt")
            .unwrap()
            .contains("return x * 2")
    );
    std::fs::remove_file(&file).unwrap();
    let saved: Table = info.call(function).unwrap();
    assert_eq!(
        saved.get::<String>("excerpt").unwrap(),
        original.get::<String>("excerpt").unwrap()
    );
    let module = dir.path().join("untracked.lua");
    std::fs::write(&module, "return function() return 42 end").unwrap();
    let function: Function = lua.load("return require('untracked')").eval().unwrap();
    std::fs::write(&module, "-- changed on disk").unwrap();
    let location: Table = info.call(function).unwrap();
    assert_eq!(location.get::<String>("status").unwrap(), "location");
    assert_eq!(
        location.get::<String>("filename").unwrap(),
        module.to_str().unwrap()
    );
    assert_eq!(location.get::<usize>("line").unwrap(), 1);
    assert!(location.get::<Option<String>>("excerpt").unwrap().is_none());
    let bytes = dir.path().join("bytes.lua");
    std::fs::write(
        &bytes,
        b"return function()\n-- \x1b[31m\xff\nreturn 42\nend",
    )
    .unwrap();
    let result = runtime.run_file(&bytes, &[]).unwrap();
    lua.globals().set("byte-fn", result[0].clone()).unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    let displayed = values(&session, "(s byte-fn)");
    assert!(displayed.contains('\u{fffd}'), "{displayed}");
    assert!(!displayed.contains('\x1b'), "{displayed}");
    assert_eq!(values(&session, "(byte-fn)"), "42");
}

#[test]
fn expired_native_and_unknown_source_are_honest_and_long_excerpts_are_bounded() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    let mut source = "(fn long-fn [x]\n".to_owned();
    for _ in 0..100 {
        source.push_str(" (print x)\n");
    }
    source.push_str(" x)");
    values(&session, &source);
    let excerpt = values(&session, "(s long-fn)");
    assert!(excerpt.contains("limited to 80 lines"), "{excerpt}");
    for _ in 0..130 {
        values(&session, "42");
    }
    assert!(values(&session, "(s long-fn)").contains("expired"));
    assert!(values(&session, "(s print)").contains("Native binding"));
    assert!(values(&session, "(s 42)").contains("expects a function"));
    assert!(values(&session, "(s h)").contains("unavailable"));
    assert!(values(&session, "(repl.search :native)").contains("repl.source"));
}

#[test]
fn discovery_and_find_do_not_call_candidate_functions_getters_or_table_metamethods() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(
        &session,
        r#"(local candidate (fn [] "Needle documented helper." (error :must-not-run)))
      (local suspicious (setmetatable {:visible candidate} {:__index (fn [...] (error :getter-ran)) :__pairs (fn [...] (error :pairs-ran)) :__tostring (fn [...] (error :printer-ran))}))
      (local alias suspicious)
      (tset suspicious :cycle suspicious)"#,
    );
    let search = values(&session, "(repl.search :NEEDLE)");
    assert!(search.contains("suspicious.visible [function]"), "{search}");
    assert!(search.contains("alias.visible [function]"), "{search}");
    assert!(values(&session, "(repl.search :%)").contains("No loaded names/docs"));
    assert!(values(&session, ",find suspicious.visible").contains("(local candidate"));
    for command in [
        ",find suspicious.missing",
        ",find (candidate)",
        ",find when",
    ] {
        let events = submit(&session, command);
        assert!(
            matches!(events.as_slice(), [Event::Error{kind,message,..}] if kind == "Repl" && !message.contains("-ran") && !message.contains("must-not-run")),
            "{events:?}"
        );
    }
    assert_eq!(values(&session, "42"), "42");
}

#[test]
fn search_includes_loaded_modules_extensions_and_reports_its_work_bound() {
    let runtime = Runtime::new().unwrap();
    runtime.lua().load(r#"
      local repl = require('repl')
      package.loaded['sample.tools'] = {work = repl.doc(function() error('never') end,{doc='Special quarry helper.'})}
      repl.use {name='example',exports={quarry=repl.doc(function() error('never') end,{doc='Quarry extension.'})}}
      _G.wide = {}; for n=1,5000 do _G.wide['field'..n] = n end
    "#).exec().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    let search = values(&session, "(repl.search :quarry)");
    assert!(search.contains("quarry [function]"), "{search}");
    assert!(search.contains("Search limited"), "{search}");
    runtime
        .lua()
        .globals()
        .set("wide", mlua::Value::Nil)
        .unwrap();
    assert!(
        values(&session, "(repl.search :quarry)").contains("module/sample.tools.work [function]")
    );
}
