use std::path::Path;
use std::process::{Command, Output};

use fino::{DiagnosticError, Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table, Value};

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, source).unwrap();
}

fn run(cwd: &Path, script: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(cwd)
        .env("TERM", "dumb")
        .arg(script)
        .output()
        .unwrap()
}

#[test]
fn file_imports_use_script_root_across_languages_packages_macros_and_coroutines() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project ; ? café");
    let cwd = temp.path().join("caller");
    write(&cwd, "cwd.txt", "CWD");
    write(&cwd, "shadow.lua", "return 'WRONG'");
    write(&cwd, "fallback.fnl", ":FALLBACK");
    write(&project, "shadow.fnl", ":LOCAL_FENNEL");
    write(&project, "lua_module.lua", "return {tag='LOCAL_LUA'}");
    write(&project, "child_only.lua", "return 'CHILD'");
    write(&project, "tie.lua", "return 'LUA_FIRST'");
    write(&project, "tie.fnl", ":WRONG");
    write(
        &project,
        "pkg/init.fnl",
        "{:tag (. (require :pkg.dep) :tag)}",
    );
    write(&project, "pkg/dep.lua", "return {tag='NESTED'}");
    write(&project, "lua_pkg/init.lua", "return 'LUA_INIT'");
    write(&project, "fnl_mac.fnlm", "{:twice (fn [x] `(+ ,x ,x))}");
    write(&project, "fnl_mac.fnl", "(error :WRONG_MACRO_SUFFIX)");
    write(&project, "macro_pkg/init-macros.fnl", "{:id (fn [x] x)}");
    write(&project, "fnl_mac.lua", "error('WRONG_MACRO_LANGUAGE')");
    write(
        &project,
        "lua_mac.lua",
        "return {twice=function(x) return list(sym('+'),x,x) end}",
    );
    write(
        &project,
        "macro_user.fnl",
        "(import-macros {:twice twice} :fnl_mac) (import-macros {:twice lua-twice} :lua_mac) (import-macros {:id id} :macro_pkg) {:value (id (+ (twice 10) (lua-twice 11)))}",
    );
    write(
        &project,
        "main.fnl",
        r#"
      (local fallback (require :fallback))
      (print (require :shadow) (. (require :lua_module) :tag) (require :tie)
             (. (require :pkg) :tag) (require :lua_pkg) (. (require :macro_user) :value)
             fallback)
      (local file (assert (io.open "cwd.txt"))) (print (file:read :a)) (file:close)
      (print (coroutine.resume (coroutine.create (fn [] (let [value (require :child_only)] value)))))
    "#,
    );
    write(
        &project,
        "main.lua",
        r#"
      print(require('shadow'), require('lua_module').tag, require('tie'),
            require('pkg').tag, require('lua_pkg'), require('macro_user').value,
            (require('fallback')))
      local file=assert(io.open('cwd.txt')); print(file:read('*a')); file:close()
      print(coroutine.resume(coroutine.create(function() return (require('child_only')) end)))
    "#,
    );
    for name in ["main.fnl", "main.lua"] {
        let out = run(&cwd, &project.join(name));
        assert!(out.status.success(), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "LOCAL_FENNEL\tLOCAL_LUA\tLUA_FIRST\tNESTED\tLUA_INIT\t42\tFALLBACK\nCWD\ntrue\tCHILD\n"
        );
    }
}

fn paths(runtime: &Runtime) -> (String, String, String, usize, usize) {
    runtime.lua().load("local f=require('fennel'); return package.path, f.path, f['macro-path'], #package.searchers, #f['macro-searchers']").eval().unwrap()
}

fn absent(runtime: &Runtime, name: &str) {
    let require: Function = runtime.lua().globals().get("require").unwrap();
    assert!(
        require.call::<Value>(name).is_err(),
        "leaked script root for {name}"
    );
}

#[test]
fn roots_unwind_on_success_error_compile_failure_and_interrupt_without_changing_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    write(root, "only_here.lua", "return 'only here'");
    let runtime = Runtime::new().unwrap();
    let before = paths(&runtime);
    runtime
        .lua()
        .globals()
        .set(
            "stop",
            runtime
                .lua()
                .create_function({
                    let interrupt = runtime.interrupt_handle();
                    move |_, ()| {
                        assert!(interrupt.request());
                        Ok(())
                    }
                })
                .unwrap(),
        )
        .unwrap();
    for (source, error) in [
        ("return 42", false),
        ("error('runtime failure')", true),
        ("return )", true),
        ("stop(); while true do end", true),
    ] {
        write(root, "script.lua", source);
        let result = runtime.run_file(&root.join("script.lua"), &[]);
        assert_eq!(result.is_err(), error, "{result:?}");
        if source.starts_with("stop") {
            assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());
        }
        assert_eq!(paths(&runtime), before);
        absent(&runtime, "only_here");
    }
    write(
        root,
        "script.fnl",
        "(import-macros {:oops oops} :broken_mac)",
    );
    write(root, "broken_mac.fnl", "(error :macro-failure)");
    assert!(runtime.run_file(&root.join("script.fnl"), &[]).is_err());
    absent(&runtime, "only_here");
    assert_eq!(paths(&runtime), before);
    write(root, "looper.fnl", "(stop) (while true)");
    write(root, "script.fnl", "(require :looper)");
    let error = runtime.run_file(&root.join("script.fnl"), &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    absent(&runtime, "only_here");
    assert_eq!(paths(&runtime), before);
    // A filename-looking label cannot grant raw source a file import root.
    assert!(
        runtime
            .run_source(
                b"return require('only_here')",
                &root.join("label.lua").to_string_lossy(),
                ScriptLanguage::Lua,
                &[]
            )
            .is_err()
    );
    // An uncached lazy require in an exported closure also has no persistent root.
    write(
        root,
        "late.lua",
        "return function() return require('only_here') end",
    );
    let returned = runtime.run_file(&root.join("late.lua"), &[]).unwrap();
    assert!(
        returned[0]
            .as_function()
            .unwrap()
            .call::<Value>(())
            .is_err()
    );
}

#[test]
fn preload_cache_and_configured_fallback_paths_keep_their_existing_meaning() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    let fallback = temp.path().join("configured");
    for (root, tag) in [(&a, "A"), (&b, "B")] {
        write(root, "shared.lua", &format!("return {{tag='{tag}'}}"));
        write(root, "preferred.lua", "error('preload must win')");
        write(
            root,
            "script.lua",
            "return require('shared'), require('preferred'), require('external')",
        );
    }
    write(&fallback, "external.lua", "return 'CONFIGURED'");
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("fallback_root", fallback.to_str().unwrap())
        .unwrap();
    runtime.lua().load("package.path=fallback_root..'/?.lua;'..package.path; package.preload.preferred=function() return 'PRELOAD' end").exec().unwrap();
    let before = paths(&runtime);
    let first = runtime.run_file(&a.join("script.lua"), &[]).unwrap();
    let second = runtime.run_file(&b.join("script.lua"), &[]).unwrap();
    assert_eq!(first[0], second[0]);
    assert_eq!(first[1].as_string().unwrap().to_str().unwrap(), "PRELOAD");
    assert_eq!(
        first[2].as_string().unwrap().to_str().unwrap(),
        "CONFIGURED"
    );
    runtime
        .lua()
        .load("package.loaded.shared=nil")
        .exec()
        .unwrap();
    let fresh = runtime.run_file(&b.join("script.lua"), &[]).unwrap();
    assert_ne!(fresh[0], first[0]);
    assert_eq!(
        fresh[0].as_table().unwrap().get::<String>("tag").unwrap(),
        "B"
    );
    assert_eq!(paths(&runtime), before);
    write(
        &a,
        "set_path.lua",
        "package.path='explicit-user-path'; return 42",
    );
    runtime.run_file(&a.join("set_path.lua"), &[]).unwrap();
    assert_eq!(paths(&runtime).0, "explicit-user-path");
}

#[test]
fn local_module_errors_keep_filename_snapshots_and_do_not_fall_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("scripts");
    let runtime = Runtime::new().unwrap();
    write(
        &root,
        "functions.lua",
        "return {run=function()\nerror('ORIGINAL_LUA')\nend}",
    );
    write(
        &root,
        "functions_fnl.fnl",
        "{:run (fn [] \"Local helper doc.\" (error :ORIGINAL_FENNEL))}",
    );
    write(
        &root,
        "main.lua",
        "return require('functions'), require('functions_fnl')",
    );
    let result = runtime.run_file(&root.join("main.lua"), &[]).unwrap();
    std::fs::remove_file(root.join("functions.lua")).unwrap();
    std::fs::remove_file(root.join("functions_fnl.fnl")).unwrap();
    for (index, original) in [(0, "ORIGINAL_LUA"), (1, "ORIGINAL_FENNEL")] {
        runtime
            .lua()
            .globals()
            .set(
                "fixture_fn",
                result[index]
                    .as_table()
                    .unwrap()
                    .get::<Function>("run")
                    .unwrap(),
            )
            .unwrap();
        let info: Table = runtime
            .lua()
            .load("return repl.source_info(fixture_fn)")
            .eval()
            .unwrap();
        assert_eq!(info.get::<String>("status").unwrap(), "available");
        assert!(info.get::<String>("excerpt").unwrap().contains(original));
        let error = runtime
            .run_source(b"fixture_fn()", "<caller>", ScriptLanguage::Lua, &[])
            .unwrap_err();
        let report = error.downcast_ref::<DiagnosticError>().unwrap();
        assert!(
            report
                .diagnostic
                .render(&report.kind, &report.message, false)
                .contains(original)
        );
    }
    let doc: String = runtime
        .lua()
        .load("return repl.help(fixture_fn).text")
        .eval()
        .unwrap();
    assert!(doc.contains("Local helper doc."), "{doc}");
    write(&root, "bad.lua", "return )");
    write(&root, "bad.fnl", ":SHOULD_NOT_LOAD");
    write(&root, "bad_main.lua", "return require('bad')");
    let error = runtime
        .run_file(&root.join("bad_main.lua"), &[])
        .unwrap_err();
    let report = error.downcast_ref::<DiagnosticError>().unwrap();
    assert_eq!(report.kind, "Parse");
    assert_eq!(
        report.diagnostic.location.as_ref().unwrap().filename,
        std::fs::canonicalize(root.join("bad.lua"))
            .unwrap()
            .to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn symlink_scripts_use_target_siblings_and_keep_the_invocation_path_in_arg() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let launch = temp.path().join("launch");
    write(&project, "helper.fnl", ":TARGET");
    write(&project, "script", "(print (require :helper) (. arg 0))");
    write(&launch, "helper.lua", "return 'WRONG'");
    std::os::unix::fs::symlink(project.join("script"), launch.join("command")).unwrap();
    let out = run(&launch, Path::new("command"));
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"TARGET\tcommand\n");
}
