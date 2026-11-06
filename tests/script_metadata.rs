use fino::{Runtime, ScriptLanguage};
use mlua::{Function, Table, Value};

fn metadata(runtime: &Runtime, function: Function) -> Table {
    let fennel: Table = runtime
        .lua()
        .globals()
        .get::<Function>("require")
        .unwrap()
        .call("fennel")
        .unwrap();
    fennel
        .get::<Table>("metadata")
        .unwrap()
        .raw_get(function)
        .unwrap()
}

fn help(runtime: &Runtime, function: Function) -> String {
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    repl.get::<Function>("help")
        .unwrap()
        .call::<Table>(function)
        .unwrap()
        .get("text")
        .unwrap()
}

#[test]
fn file_functions_aliases_closures_and_macro_functions_keep_actual_metadata() {
    let dir = tempfile::Builder::new()
        .prefix("fino script café ")
        .tempdir()
        .unwrap();
    let script = dir.path().join("extensionless");
    std::fs::write(
        &script,
        r#"#!/usr/bin/env fino
(local state {:calls 0 :constructed 0})
(macro identity-function [name] `(fn ,name [value#] "Macro identity documentation." value#))
(identity-function from-macro)
(fn greet [name ...]
  "Greet documentation without calling the function for help."
  (set state.calls (+ state.calls 1))
  (values name nil false ...))
(fn factory [prefix]
  "Construct a documented closure."
  (set state.constructed (+ state.constructed 1))
  (fn [suffix] "Captured suffix documentation." (.. prefix suffix)))
(local inner (factory "hello-"))
(values {: state : greet :alias greet : inner : from-macro} nil false nil)
"#,
    )
    .unwrap();
    let runtime = Runtime::new().unwrap();
    let results = runtime.run_file(&script, &["two words".into()]).unwrap();
    assert_eq!(results.len(), 4);
    assert!(results[1].is_nil() && results[3].is_nil());
    assert_eq!(results[2].as_boolean(), Some(false));
    let workspace = results[0].as_table().unwrap();
    let greet: Function = workspace.get("greet").unwrap();
    let alias: Function = workspace.get("alias").unwrap();
    assert_eq!(greet, alias);
    let info = metadata(&runtime, greet.clone());
    let args: Table = info.get("fnl/arglist").unwrap();
    assert_eq!(args.get::<String>(1).unwrap(), "name");
    assert_eq!(args.get::<String>(2).unwrap(), "...");
    let before = help(&runtime, greet.clone());
    assert!(
        before.contains("name ...") && before.contains("Greet documentation"),
        "{before}"
    );
    assert_eq!(before, help(&runtime, alias));
    let inner: Function = workspace.get("inner").unwrap();
    assert!(help(&runtime, inner.clone()).contains("Captured suffix documentation."));
    let macro_function: Function = workspace.get("from-macro").unwrap();
    assert!(help(&runtime, macro_function.clone()).contains("Macro identity documentation."));
    let state: Table = workspace.get("state").unwrap();
    assert_eq!(state.get::<i64>("calls").unwrap(), 0);
    assert_eq!(state.get::<i64>("constructed").unwrap(), 1);
    // Documentation belongs to the value, not a lookup of the current file.
    std::fs::write(&script, "(error :REPLACED_FILE_MUST_NOT_EXECUTE)").unwrap();
    assert_eq!(help(&runtime, greet.clone()), before);
    std::fs::remove_file(&script).unwrap();
    assert_eq!(help(&runtime, greet.clone()), before);
    let values = greet.call::<mlua::MultiValue>(("Ada", "tail")).unwrap();
    assert_eq!(values.len(), 4);
    assert_eq!(values[0].as_string().unwrap().to_str().unwrap(), "Ada");
    assert!(values[1].is_nil());
    assert_eq!(values[2].as_boolean(), Some(false));
    assert_eq!(values[3].as_string().unwrap().to_str().unwrap(), "tail");
    assert_eq!(inner.call::<String>("world").unwrap(), "hello-world");
    assert_eq!(macro_function.call::<i64>(42).unwrap(), 42);
    assert_eq!(state.get::<i64>("calls").unwrap(), 1);
    assert!(
        runtime
            .lua()
            .globals()
            .get::<Value>("greet")
            .unwrap()
            .is_nil()
    );
    assert!(
        runtime
            .lua()
            .globals()
            .get::<Value>("from-macro")
            .unwrap()
            .is_nil()
    );
}

#[test]
fn inline_and_stdin_api_sources_share_metadata_but_lua_gets_no_invented_docs() {
    let runtime = Runtime::new().unwrap();
    for label in ["<command>", "<stdin>"] {
        let values = runtime
            .run_source(
                br#"(fn [value] "Source chunk documentation." value)"#,
                label,
                ScriptLanguage::Fennel,
                &[],
            )
            .unwrap();
        let function = values[0].as_function().unwrap().clone();
        assert!(help(&runtime, function).contains("Source chunk documentation."));
    }
    let values = runtime
        .run_source(
            b"return function(value) return value end",
            "lua",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    let info = help(&runtime, values[0].as_function().unwrap().clone());
    assert!(info.contains("#<undocumented>"), "{info}");
}

#[test]
fn checks_and_emitted_lua_remain_runtime_free_and_metadata_does_not_keep_functions_alive() {
    let runtime = Runtime::new().unwrap();
    let values = runtime
        .run_source(
            br#"(fn [x] "A transient function." x)"#,
            "transient",
            ScriptLanguage::Fennel,
            &[],
        )
        .unwrap();
    assert!(
        help(&runtime, values[0].as_function().unwrap().clone()).contains("A transient function.")
    );
    let weak = runtime.lua().create_table().unwrap();
    let mt = runtime.lua().create_table().unwrap();
    mt.set("__mode", "v").unwrap();
    weak.set_metatable(Some(mt)).unwrap();
    weak.set(1, values[0].clone()).unwrap();
    drop(values);
    runtime.lua().gc_collect().unwrap();
    runtime.lua().gc_collect().unwrap();
    assert!(weak.get::<Value>(1).unwrap().is_nil());
    let source = br#"(global body-ran true) (fn [x] "Compiled documentation." (+ x 2))"#;
    runtime
        .check_source(source, "check", ScriptLanguage::Fennel)
        .unwrap();
    assert!(
        runtime
            .lua()
            .globals()
            .get::<Value>("body-ran")
            .unwrap()
            .is_nil()
    );
    let emitted = runtime.compile_source(source, "compile").unwrap();
    assert!(!String::from_utf8_lossy(&emitted).contains("metadata"));
    let standalone = mlua::Lua::new();
    standalone
        .load("require=function() error('NO_FENNEL_DEPENDENCY') end")
        .exec()
        .unwrap();
    let function: Function = standalone.load(&emitted).eval().unwrap();
    assert_eq!(function.call::<i64>(40).unwrap(), 42);
}

#[test]
fn metadata_remains_on_functions_created_before_failure_and_explicit_docs_can_override() {
    let runtime = Runtime::new().unwrap();
    let error = runtime
        .run_source(
            br#"
        (global saved-helper (fn [value] "Before failure documentation." value))
        (error :STOP_AFTER_DEFINITION)
    "#,
            "failure",
            ScriptLanguage::Fennel,
            &[],
        )
        .unwrap_err();
    assert!(error.to_string().contains("STOP_AFTER_DEFINITION"));
    let function: Function = runtime.lua().globals().get("saved-helper").unwrap();
    assert!(help(&runtime, function.clone()).contains("Before failure documentation."));
    runtime
        .lua()
        .load("repl.doc(_G['saved-helper'], {args={'renamed'}, doc='Explicit host override.'})")
        .exec()
        .unwrap();
    let updated = help(&runtime, function.clone());
    assert!(updated.contains("renamed") && updated.contains("Explicit host override."));
    assert!(!updated.contains("Before failure documentation."));
    assert_eq!(function.call::<i64>(42).unwrap(), 42);
}
