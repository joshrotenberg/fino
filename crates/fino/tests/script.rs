use std::{
    cell::RefCell,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    rc::Rc,
};

use fino::{
    Entry,
    mlua::{Lua, Table, Value},
};

const SCRIPT: &str = r#"--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local helper = require("./helper")
local ctx, argv = host.arguments(...)
local message = table.concat(argv, "|")
io["write-line"](ctx, message)
return {message = message, helper = helper}, "extra"
"#;

fn fixture(dir: &Path) {
    fs::write(dir.join("entry.luau"), SCRIPT).unwrap();
    fs::write(dir.join("helper.clj"), "{:value 42}").unwrap();
}

fn run(program: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn fino() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_fino"))
}

fn assert_output(output: &Output, expected: &[u8]) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, expected);
}

const REPL: &[u8] = br#"workspace.message
(rawequal workspace.helper (require "./helper"))
(set! workspace.helper.value 9)
(:value (require "./helper"))
(get argv 2)
"#;
const SESSION: &[u8] = b"--help|--\n\"--help|--\"\ntrue\nnil\n9\n\"--\"\n";

#[test]
fn cli_checks_then_runs_a_top_level_script_and_reuses_its_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fixture(dir);
    assert_output(&run(fino(), dir, &["check", "entry.luau"], b""), b"");
    assert_output(
        &run(fino(), dir, &["entry.luau", "--help", "--"], b""),
        b"--help|--\n",
    );
    assert_output(
        &run(fino(), dir, &["-i", "entry.luau", "--help", "--"], REPL),
        SESSION,
    );

    let task = run(fino(), dir, &["task", "entry.luau", "status"], b"");
    assert!(!task.status.success());
    assert!(task.stdout.is_empty(), "{task:?}");
    assert!(String::from_utf8_lossy(&task.stderr).contains("do not export named tasks"));

    fs::write(
        dir.join("entry.luau"),
        SCRIPT.replace("ctx, message)", "ctx, 42)"),
    )
    .unwrap();
    let checked = run(fino(), dir, &["check", "entry.luau"], b"");
    assert!(!checked.status.success());
    assert!(checked.stdout.is_empty(), "{checked:?}");
    let error = String::from_utf8_lossy(&checked.stderr);
    assert!(
        error.contains("entry.luau:8:") && error.contains("number"),
        "{error}"
    );

    fs::write(
        dir.join("entry.luau"),
        SCRIPT.replace("ctx, argv = host", "ctx, argv: {number} = host"),
    )
    .unwrap();
    let checked = run(fino(), dir, &["check", "entry.luau"], b"");
    assert!(!checked.status.success());
    let error = String::from_utf8_lossy(&checked.stderr);
    assert!(
        error.contains("entry.luau:6:") && error.contains("{number}") && error.contains("string"),
        "{error}"
    );
}

#[test]
fn embedded_script_is_callable_with_host_providers_and_shares_module_identity()
-> fino::mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    fixture(temp.path());
    let lua = Lua::new();
    let output = Rc::new(RefCell::new(Vec::new()));
    let captured = output.clone();
    let ctx = lua.create_table()?;
    let io = lua.create_table()?;
    io.raw_set(
        "write-line",
        lua.create_function(move |_, line: String| {
            captured.borrow_mut().push(line);
            Ok(())
        })?,
    )?;
    ctx.raw_set("io", &io)?;

    let Entry::Script(script) = fino::load_entry(&lua, &temp.path().join("entry.luau"))? else {
        panic!("expected a runnable top-level script");
    };
    assert!(output.borrow().is_empty());
    let helper = fino::load_module(&lua, &temp.path().join("helper.clj"))?;
    for word in ["from Rust", "again"] {
        let args = lua.create_sequence_from([word])?;
        let workspace: Table = script.call((&ctx, args))?;
        assert_eq!(workspace.raw_get::<String>("message")?, word);
        assert_eq!(workspace.raw_get::<Table>("helper")?, helper);
    }
    assert_eq!(output.borrow().as_slice(), ["from Rust", "again"]);
    assert!(lua.globals().raw_get::<Value>("ctx")?.is_nil());
    assert!(lua.globals().raw_get::<Value>("argv")?.is_nil());
    Ok(())
}

#[test]
fn an_entry_script_cannot_be_required_as_a_module() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fixture(dir);
    let importer = dir.join("importer.luau");
    fs::write(&importer, "return require('./entry')").unwrap();

    let expected = "entry.luau: top-level Luau scripts must be run as entries";
    let lua = Lua::new();
    let error = fino::load_module(&lua, &importer).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
    let error = fino::check_file(&importer).unwrap_err();
    assert!(error.contains(expected), "{error}");
    let Err(error) = fino::bundle::build(&importer, false) else {
        panic!("bundler accepted a top-level script as a module");
    };
    assert!(error.contains(expected), "{error}");
}

#[test]
fn entry_loading_keeps_a_cached_module_until_a_new_vm_is_used() -> fino::mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let entry = temp.path().join("entry.luau");
    fs::write(&entry, "return { value = 42 }")?;
    let lua = Lua::new();
    let original = fino::load_module(&lua, &entry)?;
    fs::write(&entry, SCRIPT)?;

    let Entry::Module(exports) = fino::load_entry(&lua, &entry)? else {
        panic!("cached entry changed from a module to a script");
    };
    assert_eq!(exports, original);
    assert_eq!(fino::load_module(&lua, &entry)?, original);
    assert!(matches!(
        fino::load_entry(&Lua::new(), &entry)?,
        Entry::Script(_)
    ));
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_script_bundles_run_and_keep_the_repl_workspace_live() {
    let project = tempfile::tempdir().unwrap();
    fixture(project.path());
    let install = tempfile::tempdir().unwrap();
    let mut apps = Vec::new();
    for (name, options) in [("source", [].as_slice()), ("bytecode", &["--bytecode"])] {
        let app = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let mut args = vec!["build"];
        args.extend_from_slice(options);
        args.extend(["entry.luau", "-o", &app]);
        assert_output(&run(fino(), project.path(), &args, b""), b"");
        let relocated = install.path().join(&app);
        fs::rename(project.path().join(app), &relocated).unwrap();
        apps.push(relocated);
    }
    project.close().unwrap();
    for app in apps {
        assert_output(
            &run(&app, install.path(), &["--help", "--"], b""),
            b"--help|--\n",
        );
        assert_output(
            &run(&app, install.path(), &["-i", "--help", "--"], REPL),
            SESSION,
        );
    }
}
