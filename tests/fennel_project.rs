use std::path::Path;

use fino::{
    DiagnosticError, FennelProject, Interrupted, Project, ProjectFile, ProjectFormat, Runtime,
    ScriptLanguage,
};
use mlua::{Function, Table, Value};

fn write(root: &Path, name: &str, source: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, source).unwrap();
}

#[test]
fn selection_is_nearest_inert_ambiguous_and_does_not_descend_into_nonfiles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "fino.toml", "version=1");
    write(
        root,
        "child/fino.fnl",
        "(error :CONFIG_MUST_NOT_RUN_DURING_SELECTION)",
    );
    std::fs::create_dir(root.join("child/deeper")).unwrap();
    let selected = ProjectFile::discover(&root.join("child/deeper")).unwrap();
    assert_eq!(selected.format(), ProjectFormat::Fennel);
    assert_eq!(
        selected.manifest(),
        root.join("child/fino.fnl").canonicalize().unwrap()
    );
    assert!(FennelProject::load(&Runtime::new().unwrap(), selected.manifest()).is_err());
    write(root, "child/fino.toml", "version=1");
    assert!(
        ProjectFile::discover(&root.join("child/deeper"))
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
    assert!(ProjectFile::select(&root.join("child")).is_err());
    assert_eq!(
        ProjectFile::select(&root.join("child/fino.toml"))
            .unwrap()
            .format(),
        ProjectFormat::Toml
    );
    // The old embedding API remains strictly TOML despite a Fennel neighbor.
    assert!(Project::load(&root.join("child")).is_ok());
    std::fs::remove_file(root.join("child/fino.toml")).unwrap();
    std::fs::remove_file(root.join("child/fino.fnl")).unwrap();
    write(root, "child/fino.fnl/fino.toml", "version=1");
    assert!(
        ProjectFile::discover(&root.join("child/deeper"))
            .unwrap_err()
            .to_string()
            .contains("not a regular file")
    );
    assert!(ProjectFile::select(&root.join("missing")).is_err());
    assert!(ProjectFile::discover(&root.join("fino.toml")).is_err());
}

#[test]
fn load_retains_original_closures_and_metadata_without_calling_tasks() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "fino.fnl",
        r#"
(assert (and (= (# arg) 0) (= nil (. arg 1)) (= (select :# ...) 0)))
(set _G.config-loads (+ (or _G.config-loads 0) 1))
(local shared {:calls 0})
(fn hello [name ...]
  "Return the same shared workspace and exact extra values."
  (set shared.calls (+ shared.calls 1))
  (set shared.name name)
  (values shared hello nil false nil ...))
{:version 1 :tasks {:hello {:run hello :description "Say hello" :args ["NAME"]}
                    :optional {:run (fn [] (require :MISSING_OPTIONAL))}}}
"#,
    );
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load("arg={sentinel=true}; original_arg=arg")
        .exec()
        .unwrap();
    let project = FennelProject::load(&runtime, &dir.path().join("fino.fnl")).unwrap();
    runtime
        .lua()
        .load("assert(arg==original_arg and _G['config-loads']==1)")
        .exec()
        .unwrap();
    assert_eq!(
        project
            .tasks()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["hello", "optional"]
    );
    assert_eq!(project.task("hello").unwrap().args, ["NAME"]);
    let function = project.task("hello").unwrap().function().clone();
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    let help: Table = repl
        .get::<Function>("help")
        .unwrap()
        .call(function.clone())
        .unwrap();
    assert!(
        help.get::<String>("text")
            .unwrap()
            .contains("same shared workspace")
    );
    // Replacing the source and original config cannot replace retained dispatch.
    write(dir.path(), "fino.fnl", "(error :DO_NOT_RELOAD)");
    runtime
        .lua()
        .globals()
        .set("config", project.config().clone())
        .unwrap();
    runtime.lua().load("config.paths={'different'}; config.tasks.hello={description='changed',run=function() error('REPLACED') end}").exec().unwrap();
    assert_eq!(project.task("hello").unwrap().description, "Say hello");
    project.configure().unwrap();
    let values = project
        .invoke("hello", &["two words".into(), "--help".into()])
        .unwrap();
    assert_eq!(values.len(), 6);
    assert_eq!(values[1].as_function().unwrap(), &function);
    assert!(values[2].is_nil() && values[4].is_nil());
    assert_eq!(values[3].as_boolean(), Some(false));
    assert_eq!(values[5].as_string().unwrap().to_str().unwrap(), "--help");
    let shared = values[0].as_table().unwrap();
    assert_eq!(shared.get::<i64>("calls").unwrap(), 1);
    let other = Runtime::new().unwrap();
    let again = project.invoke("hello", &["Ada".into()]).unwrap();
    assert_eq!(again[0].as_table().unwrap(), shared);
    assert_eq!(shared.get::<i64>("calls").unwrap(), 2);
    assert!(
        other
            .lua()
            .globals()
            .get::<Value>("config-loads")
            .unwrap()
            .is_nil()
    );
    runtime.lua().load("assert(arg[0]=='<task:hello>' and arg[1]=='Ada' and arg.n==1); assert(_G['config-loads']==1)").exec().unwrap();
    assert!(project.invoke("missing", &[]).is_err());
    let error = project.invoke("optional", &[]).unwrap_err();
    assert!(error.downcast_ref::<DiagnosticError>().is_some(), "{error}");
}

#[test]
fn raw_validation_rejects_bad_metadata_without_callbacks_and_restores_arg() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "fino.fnl", "(. _G :config_value)");
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        callbacks=0
        mt={__index=function() callbacks=callbacks+1; error('GETTER') end,
            __pairs=function() callbacks=callbacks+1; error('PAIRS') end,
            __len=function() callbacks=callbacks+1; error('LEN') end,
            __tostring=function() callbacks=callbacks+1; error('STRINGIFIED') end}
        arg={sentinel=true}; original_arg=arg
    "#,
        )
        .exec()
        .unwrap();
    for expression in [
        "nil",
        "false",
        "{version=2}",
        "{version=1,extra=true}",
        "setmetatable({version=1},mt)",
        "{version=1,paths=false}",
        "{version=1,paths={'/absolute'}}",
        "{version=1,paths={''}}",
        "{version=1,paths={[1]='.',[3]='src'}}",
        "{version=1,paths={'.',other='x'}}",
        "{version=1,paths=setmetatable({'.'},mt)}",
        "{version=1,['macro-paths']={false}}",
        "{version=1,tasks=false}",
        "{version=1,tasks=setmetatable({},mt)}",
        "{version=1,tasks={['bad name']={run=function() end}}}",
        "{version=1,tasks={x=function() end}}",
        "{version=1,tasks={x={run=false}}}",
        "{version=1,tasks={x=setmetatable({run=function() end},mt)}}",
        "{version=1,tasks={x={run=function() end,unknown=true}}}",
        "{version=1,tasks={x={run=function() end,description=1}}}",
        "{version=1,tasks={x={run=function() end,description='bad\\ntext'}}}",
        "{version=1,tasks={x={run=function() end,args={''}}}}",
        "{version=1,tasks={x={run=function() end,args={false}}}}",
        "{version=1,tasks={x={run=function() end,args=setmetatable({},mt)}}}",
        "{version=1,tasks={[setmetatable({},mt)]={run=function() end}}}",
        "{version=1,tasks={x={run=function() end},y={run=io.stdout}}}",
    ] {
        let value: Value = runtime
            .lua()
            .load(format!("return {expression}"))
            .eval()
            .unwrap();
        runtime.lua().globals().set("config_value", value).unwrap();
        let error = FennelProject::load(&runtime, &dir.path().join("fino.fnl"))
            .err()
            .expect(expression);
        assert!(
            !error.to_string().contains("GETTER"),
            "{expression}: {error}"
        );
        runtime
            .lua()
            .load("assert(arg==original_arg and callbacks==0)")
            .exec()
            .unwrap();
    }
    for source in [
        "(values)",
        "(values {:version 1} nil)",
        "(values nil {:version 1})",
    ] {
        write(dir.path(), "fino.fnl", source);
        assert!(FennelProject::load(&runtime, &dir.path().join("fino.fnl")).is_err());
        runtime
            .lua()
            .load("assert(arg==original_arg)")
            .exec()
            .unwrap();
    }
}

#[test]
fn config_bootstrap_scope_unwinds_and_validated_roots_support_late_runtime_and_macro_imports() {
    let dir = tempfile::Builder::new()
        .prefix("fino project ; ? café ")
        .tempdir()
        .unwrap();
    let root = dir.path();
    write(root, "boot.lua", "return {answer=40}");
    write(root, "late.lua", "error('CONFIG_ROOT_MUST_UNWIND')");
    write(
        root,
        "src/late.fnl",
        "(import-macros {:plus plus} :maths) {:answer (plus 40)}",
    );
    write(root, "macros/maths.fnlm", "{:plus (fn [n] `(+ ,n 2))}");
    write(
        root,
        "fino.fnl",
        r#"
(local boot (require :boot))
{:version 1 :paths ["src"] :macro-paths ["macros"]
 :tasks {:late {:run (fn [] (values (require :late) boot))}}}
"#,
    );
    let runtime = Runtime::new().unwrap();
    let before: (String, String) = runtime
        .lua()
        .load("return package.path,require('fennel').path")
        .eval()
        .unwrap();
    let cwd = std::env::current_dir().unwrap();
    let project = FennelProject::load(&runtime, &root.join("fino.fnl")).unwrap();
    assert_eq!(project.paths(), [root.canonicalize().unwrap().join("src")]);
    assert_eq!(
        project.macro_paths(),
        [root.canonicalize().unwrap().join("macros")]
    );
    project.configure().unwrap();
    let values = project.invoke("late", &[]).unwrap();
    assert_eq!(
        values[0].as_table().unwrap().get::<i64>("answer").unwrap(),
        42
    );
    assert_eq!(
        values[1].as_table().unwrap().get::<i64>("answer").unwrap(),
        40
    );
    assert_eq!(
        before,
        runtime
            .lua()
            .load("return package.path,require('fennel').path")
            .eval::<(String, String)>()
            .unwrap()
    );
    assert_eq!(cwd, std::env::current_dir().unwrap());
    // Normal Lua cache/preload precedence is retained across later calls.
    runtime
        .lua()
        .load("package.loaded.late=nil; package.preload.late=function() return {answer=99} end")
        .exec()
        .unwrap();
    assert_eq!(
        project.invoke("late", &[]).unwrap()[0]
            .as_table()
            .unwrap()
            .get::<i64>("answer")
            .unwrap(),
        99
    );
}

#[test]
fn config_failure_preserves_prior_effects_arg_and_previously_configured_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "old/fino.toml", "version=1");
    write(root, "old/kept.lua", "return 42");
    write(
        root,
        "new/fino.fnl",
        "(set _G.prior-effect true) {:version 1 :paths [\"wrong\"] :tasks {:bad {:run false}}}",
    );
    write(root, "new/helper.lua", "return 99");
    let runtime = Runtime::new().unwrap();
    Project::load(&root.join("old"))
        .unwrap()
        .configure(&runtime)
        .unwrap();
    runtime.lua().load("arg='original'").exec().unwrap();
    assert!(FennelProject::load(&runtime, &root.join("new/fino.fnl")).is_err());
    runtime.lua().load("assert(arg=='original' and _G['prior-effect']); assert(require('kept')==42); assert(not pcall(require,'helper'))").exec().unwrap();
    write(root, "new/fino.fnl", "(error :CONFIG_FAILED)");
    let error = FennelProject::load(&runtime, &root.join("new/fino.fnl"))
        .err()
        .unwrap();
    assert!(error.downcast_ref::<DiagnosticError>().is_some(), "{error}");
    write(root, "new/fino.fnl", "(fn broken [");
    let error = FennelProject::load(&runtime, &root.join("new/fino.fnl"))
        .err()
        .unwrap();
    assert!(error.downcast_ref::<DiagnosticError>().is_some(), "{error}");
    runtime
        .lua()
        .load("assert(arg=='original')")
        .exec()
        .unwrap();
}

#[test]
fn load_and_direct_invocation_propagate_actual_typed_interruption_and_recover() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_project",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(handle.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    runtime
        .lua()
        .load("arg={sentinel=true}; original_arg=arg")
        .exec()
        .unwrap();
    write(
        dir.path(),
        "fino.fnl",
        "(set _G.kept-effect true) (stop_project) (while true)",
    );
    let error = FennelProject::load(&runtime, &dir.path().join("fino.fnl"))
        .err()
        .unwrap();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    runtime
        .lua()
        .load("assert(arg==original_arg and _G['kept-effect'])")
        .exec()
        .unwrap();
    write(
        dir.path(),
        "fino.fnl",
        "{:version 1 :tasks {:stop {:run (fn [] (stop_project) (while true))} :next {:run (fn [] 42)}}}",
    );
    let project = FennelProject::load(&runtime, &dir.path().join("fino.fnl")).unwrap();
    let error = project.invoke("stop", &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(project.invoke("next", &[]).unwrap()[0], Value::Integer(42));
    assert!(!runtime.interrupt_handle().request());
}

#[test]
fn source_check_compile_do_not_load_config_and_fresh_explicit_loads_reexecute() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "fino.fnl",
        "(set _G.loads (+ (or _G.loads 0) 1)) {:version 1 :paths [] :tasks {}}",
    );
    let runtime = Runtime::new().unwrap();
    let selection = ProjectFile::select(dir.path()).unwrap();
    runtime.check_file(selection.manifest()).unwrap();
    runtime.compile_file(selection.manifest()).unwrap();
    assert!(
        runtime
            .lua()
            .globals()
            .get::<Value>("loads")
            .unwrap()
            .is_nil()
    );
    let first = selection.load_fennel(&runtime).unwrap();
    let second = selection.load_fennel(&runtime).unwrap();
    assert_ne!(first.config(), second.config());
    assert!(first.paths().is_empty() && first.macro_paths().is_empty() && first.tasks().is_empty());
    assert_eq!(runtime.lua().globals().get::<i64>("loads").unwrap(), 2);
    runtime.lua().globals().raw_set("arg", Value::Nil).unwrap();
    selection.load_fennel(&runtime).unwrap();
    assert!(
        runtime
            .lua()
            .globals()
            .raw_get::<Value>("arg")
            .unwrap()
            .is_nil()
    );
    assert_eq!(
        runtime
            .run_source(b"42", "next", ScriptLanguage::Fennel, &[])
            .unwrap()[0],
        Value::Integer(42)
    );
}

#[cfg(unix)]
#[test]
fn symlink_selection_uses_requested_format_and_target_parent_roots() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "target/config.data", "{:version 1}");
    std::os::unix::fs::symlink(
        dir.path().join("target/config.data"),
        dir.path().join("fino.fnl"),
    )
    .unwrap();
    let selected = ProjectFile::select(dir.path()).unwrap();
    assert_eq!(selected.format(), ProjectFormat::Fennel);
    let runtime = Runtime::new().unwrap();
    let project = selected.load_fennel(&runtime).unwrap();
    assert_eq!(
        project.paths(),
        [dir.path().join("target").canonicalize().unwrap().join(".")]
    );
    assert!(
        ProjectFile::select(&dir.path().join("target/config.data"))
            .unwrap()
            .load_fennel(&runtime)
            .is_err()
    );
}
