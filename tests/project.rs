use std::path::Path;

use fino::{Project, Runtime, ScriptLanguage};

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn metadata_discovery_is_nearest_data_only_and_validated_without_dependencies() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    write(
        root,
        "fino.toml",
        "version=1\npaths=['not-installed']\n[tasks.build]\nmodule='broken'\nfunction='run'\ndescription='Static help'\nargs=['FILE']",
    );
    std::fs::create_dir_all(root.join("nested/deeper")).unwrap();
    let project = Project::discover(&root.join("nested/deeper")).unwrap();
    assert_eq!(project.tasks()["build"].description, "Static help");
    assert!(project.paths()[0].ends_with("not-installed"));
    assert_eq!(project.paths(), project.macro_paths());
    write(root, "nested/fino.toml", "version=99");
    assert!(
        Project::discover(&root.join("nested/deeper"))
            .unwrap_err()
            .to_string()
            .contains("version")
    );
    for source in [
        "version=1\nunknown=true",
        "version=1\npaths=['/absolute']",
        "version=1\n[tasks.bad]\nmodule='../escape'\nfunction='run'",
        "version=1\n[tasks.x]\nmodule='a'\nfunction='f'\nargs=[\"bad\\nlabel\"]",
        "version=1\nversion=1",
    ] {
        write(root, "invalid.toml", source);
        assert!(
            Project::load(&root.join("invalid.toml")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn project_roots_are_ordered_persistent_literal_and_separate_for_macros() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project ; ? café");
    write(
        &root,
        "fino.toml",
        "version=1\npaths=['first','second']\nmacro-paths=['macros']\n[tasks.sum]\nmodule='tasks'\nfunction='run'",
    );
    write(&root, "first/value.lua", "return 40");
    write(&root, "second/value.lua", "return -100");
    write(&root, "macros/add.fnlm", "{:add-two (fn [x] `(+ ,x 2))}");
    write(
        &root,
        "first/tasks.fnl",
        "(import-macros {:add-two plus} :add) (tset arg 1 :changed-by-initializer) {:run (fn [...] (values {:answer (plus (require :value)) :args [...]} nil false nil))}",
    );
    let project = Project::load(&root).unwrap();
    let runtime = Runtime::new().unwrap();
    let old_paths: (String, String, String) = runtime
        .lua()
        .load("local f=require('fennel'); return package.path, f.path, f['macro-path']")
        .eval()
        .unwrap();
    project.configure(&runtime).unwrap();
    let result = project
        .invoke(&runtime, "sum", &["two words".into(), "--help".into()])
        .unwrap();
    assert_eq!(result.len(), 4);
    let table = result[0].as_table().unwrap();
    assert_eq!(table.get::<i64>("answer").unwrap(), 42);
    assert_eq!(
        table
            .get::<mlua::Table>("args")
            .unwrap()
            .get::<String>(1)
            .unwrap(),
        "two words"
    );
    assert_eq!(
        table
            .get::<mlua::Table>("args")
            .unwrap()
            .get::<String>(2)
            .unwrap(),
        "--help"
    );
    assert!(result[1].is_nil() && result[3].is_nil());
    assert_eq!(result[2].as_boolean(), Some(false));
    let arg: mlua::Table = runtime.lua().globals().get("arg").unwrap();
    assert_eq!(arg.get::<String>(0).unwrap(), "<task:sum>");
    // Persistent roots cover imports performed after the task returns.
    write(&root, "second/later.fnl", "{:value 7}");
    runtime
        .run_source(
            b"assert(require('later').value == 7)",
            "late",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    let new_paths: (String, String, String) = runtime
        .lua()
        .load("local f=require('fennel'); return package.path, f.path, f['macro-path']")
        .eval()
        .unwrap();
    assert_eq!(old_paths, new_paths);
    // Script-local roots still beat project roots, except an existing cache wins.
    write(&root, "script/value.lua", "return 999");
    write(&root, "script/local.lua", "return 3");
    write(&root, "first/local.lua", "return 4");
    write(
        &root,
        "script/main.lua",
        "assert(require('local') == 3); assert(require('value') == 40)",
    );
    runtime
        .run_file(&root.join("script/main.lua"), &[])
        .unwrap();
    assert!(project.invoke(&runtime, "missing", &[]).is_err());
}
