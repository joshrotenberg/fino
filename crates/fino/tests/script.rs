use std::{
    cell::RefCell,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    rc::Rc,
    sync::{Arc, Mutex},
};

use fino::{
    Entry,
    mlua::{self, Lua, Table, Value},
};

const SCRIPT: &str = r#"--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local helper = require("./helper")
local ctx, argv = host.arguments(...)
local message = table.concat(argv, "|")
io.write_line(ctx, message)
return {message = message, helper = helper}, "extra"
"#;

fn fixture(dir: &Path) {
    fs::write(dir.join("entry.luau"), SCRIPT).unwrap();
    fs::write(dir.join("helper.luau"), "return {value = 42}").unwrap();
}

fn run(program: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    run_with(program, dir, args, None, stdin)
}

/// `repl` is the value of `FINO_REPL`, which opens the prompt in a built app.
fn run_with(program: &Path, dir: &Path, args: &[&str], repl: Option<&str>, stdin: &[u8]) -> Output {
    let mut child = Command::new(program)
        .current_dir(dir)
        .env_remove("FINO_REPL")
        .envs(repl.map(|value| ("FINO_REPL", value)))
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
rawequal(workspace.helper, require("./helper"))
workspace.helper.value = 9
require("./helper").value
argv[2]
"#;
const SESSION: &[u8] = b"--help|--\n\"--help|--\"\ntrue\n9\n\"--\"\n";

const PLAIN: &str = r#"--!strict
local helper = require("./helper")
local value: number = helper.value
print(value)
"#;
const PLAIN_REPL: &[u8] = b"workspace == nil\nrequire(\"./helper\").value\nargv[1]\n";
const PLAIN_SESSION: &[u8] = b"42\ntrue\n42\n\"literal\"\n";

fn run_plain(program: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut output = run(program, dir, args, stdin);
    // `print` in a file run writes CRLF on Windows. Runs with -i write LF.
    output.stdout = String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n")
        .into_bytes();
    output
}

#[test]
fn plain_luau_finishes_once_and_can_open_an_interactive_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("plain.luau"), PLAIN).unwrap();
    fs::write(dir.join("helper.luau"), "return {value = 42}").unwrap();
    assert_output(&run(fino(), dir, &["check", "plain.luau"], b""), b"");
    assert_output(&run_plain(fino(), dir, &["plain.luau"], b""), b"42\n");
    assert_output(
        &run(fino(), dir, &["-i", "plain.luau", "literal"], PLAIN_REPL),
        PLAIN_SESSION,
    );

    let named = run_plain(fino(), dir, &["task", "plain.luau", "report"], b"");
    assert_eq!(named.status.code(), Some(1), "{named:?}");
    assert_eq!(named.stdout, b"42\n");
    assert!(
        String::from_utf8_lossy(&named.stderr).contains(
            "plain.luau: no task \"report\", because the file returned nothing. \
             Return a table with a `tasks` table from it, or run it without a task name"
        ),
        "{named:?}"
    );

    for (name, source, diagnostic) in [
        (
            "invalid.luau",
            "return false",
            "expected a module export table, got boolean",
        ),
        (
            "multi.luau",
            "return nil, nil",
            "module must return a single export",
        ),
        (
            "plain.lua",
            "return nil",
            "expected a module export table, got nil",
        ),
    ] {
        fs::write(dir.join(name), source).unwrap();
        let output = run(fino(), dir, &[name], b"");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(diagnostic));
    }
}

#[test]
fn embedding_and_require_share_the_existing_nil_module_cache() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("plain.luau");
    fs::write(&path, "record_run(); return nil")?;
    fs::write(
        temp.path().join("importer.luau"),
        r#"return {value = require("./plain") == nil}"#,
    )?;
    let lua = Lua::new();
    let calls = Rc::new(std::cell::Cell::new(0));
    let counter = calls.clone();
    lua.globals().raw_set(
        "record_run",
        lua.create_function(move |_, ()| {
            counter.set(counter.get() + 1);
            Ok(())
        })?,
    )?;
    let Err(error) = fino::load_entry(&lua, &path) else {
        panic!("a nil result is not a module table");
    };
    assert!(
        error
            .to_string()
            .contains("expected a module export table, got nil")
    );
    assert!(fino::load_module(&lua, &path).is_err());
    assert!(fino::load_module(&lua, &temp.path().join("importer.luau"))?.raw_get::<bool>("value")?);
    assert_eq!(calls.get(), 1);
    Ok(())
}

#[test]
fn embedded_bundle_module_loaders_still_require_a_table_export() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("plain.luau");
    fs::write(&path, "return nil")?;
    let lua = Lua::new();
    let source = fino::bundle::build(&path, false).map_err(mlua::Error::runtime)?;
    let Err(error) = fino::bundle::SourceBundle::parse(&source.payload)?.load_module(&lua) else {
        panic!("a nil result is not a module table");
    };
    assert!(
        error
            .to_string()
            .contains("expected a module export table, got nil")
    );

    let bytecode = fino::bundle::build(&path, true).map_err(mlua::Error::runtime)?;
    // SAFETY: The payload came from the same Fino build in this test.
    let Err(error) = (unsafe { fino::bundle::load_entry(&lua, &bytecode.payload) }) else {
        panic!("a nil result is not a module table");
    };
    assert!(
        error
            .to_string()
            .contains("expected a module export table, got nil")
    );
    Ok(())
}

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
        "write_line",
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
    let helper = fino::load_module(&lua, &temp.path().join("helper.luau"))?;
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

#[test]
fn file_chunk_hook_follows_lazy_import_order_and_skips_cached_modules() -> fino::mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let entry = root.join("entry.luau");
    fs::write(
        &entry,
        r#"-- fino: script
mark("entry")
require("@fino/array")
local first = require("./first")
return first.value + require("./second").value
"#,
    )?;
    fs::write(
        root.join("first.luau"),
        r#"mark("first")
return require("./second")
"#,
    )?;
    fs::write(
        root.join("second.lua"),
        r#"mark("second"); return {value = 21}"#,
    )?;

    let lua = Lua::new();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let runtime_trace = trace.clone();
    lua.globals().set(
        "mark",
        lua.create_function(move |_, label: String| {
            runtime_trace.lock().unwrap().push(format!("run {label}"));
            Ok(())
        })?,
    )?;
    let load_trace = trace.clone();
    fino::set_file_chunk_hook(
        &lua,
        Some(Arc::new(move |lua, path, chunk| {
            assert_eq!(path.parent(), Some(root.as_path()));
            assert_eq!(
                chunk.info().source.as_deref(),
                Some(format!("@{}", path.display()).as_str())
            );
            // A load observer can use other VM app data.
            lua.set_app_data(());
            let name = path.file_name().unwrap().to_string_lossy();
            load_trace.lock().unwrap().push(format!("load {name}"));
            Ok(())
        })),
    )?;
    let Entry::Script(script) = fino::load_entry(&lua, &entry)? else {
        panic!("expected a runnable top-level script");
    };
    assert_eq!(trace.lock().unwrap().as_slice(), ["load entry.luau"]);
    assert_eq!(script.call::<u32>(())?, 42);
    assert_eq!(script.call::<u32>(())?, 42);
    assert_eq!(
        trace.lock().unwrap().as_slice(),
        [
            "load entry.luau",
            "run entry",
            "load first.luau",
            "run first",
            "load second.lua",
            "run second",
            "run entry"
        ]
    );
    Ok(())
}

#[test]
fn a_file_chunk_hook_can_reject_an_initializer_and_leave_it_retryable() -> fino::mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let helper = temp.path().join("helper.luau");
    let entry = temp.path().join("entry.luau");
    fs::write(&entry, "-- fino: script\nreturn require('./helper').value")?;
    fs::write(&helper, "_G.initialized = true\nreturn {value = 42}")?;
    let lua = Lua::new();
    let Entry::Script(script) = fino::load_entry(&lua, &entry)? else {
        panic!("expected a runnable top-level script");
    };
    fino::set_file_chunk_hook(
        &lua,
        Some(Arc::new(|_, _, _| {
            Err(fino::mlua::Error::runtime("rejected chunk"))
        })),
    )?;
    let error = script.call::<u32>(()).unwrap_err().to_string();
    assert!(error.contains("rejected chunk"), "{error}");
    assert!(lua.globals().get::<Value>("initialized")?.is_nil());
    fino::set_file_chunk_hook(&lua, None)?;
    assert_eq!(script.call::<u32>(())?, 42);
    assert!(lua.globals().get::<bool>("initialized")?);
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
            &run_with(&app, install.path(), &["--help", "--"], Some("1"), REPL),
            SESSION,
        );
        for value in [None, Some(""), Some("0")] {
            assert_output(
                &run_with(&app, install.path(), &["-i", "--help"], value, REPL),
                b"-i|--help\n",
            );
        }
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_plain_luau_bundles_finish_once_with_nil_workspace() {
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join("plain.luau"), PLAIN).unwrap();
    fs::write(project.path().join("helper.luau"), "return {value = 42}").unwrap();
    let install = tempfile::tempdir().unwrap();
    for (name, flags) in [("source", [].as_slice()), ("bytecode", &["--bytecode"])] {
        let filename = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let output = install.path().join(filename);
        let mut args = vec!["build"];
        args.extend_from_slice(flags);
        args.extend(["plain.luau", "-o", output.to_str().unwrap()]);
        assert_output(&run(fino(), project.path(), &args, b""), b"");
    }
    project.close().unwrap();
    for name in ["source", "bytecode"] {
        let app = install
            .path()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        assert_output(&run_plain(&app, install.path(), &[], b""), b"42\n");
        assert_output(
            &run_with(&app, install.path(), &["-i"], Some("1"), PLAIN_REPL),
            b"42\ntrue\n42\n\"-i\"\n",
        );
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn a_request_for_the_prompt_stops_at_the_app_that_gets_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = r#"local env = require("@fino/env")
local process = require("@fino/process")
local ctx, argv = ...
print(argv[1] or "inner", env.get(ctx, "FINO_REPL"))
if argv[1] then
    print(process.run(ctx, {argv[1]}, {input = "'inner prompt'\n"}).stdout)
end
"#;
    fs::write(dir.join("main.luau"), source).unwrap();
    let app = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let app = app.to_str().unwrap();
    assert_output(
        &run(fino(), dir, &["build", "main.luau", "-o", app], b""),
        b"",
    );
    // Each run prints its first argument and the variable, then what the prompt read.
    let lines = |args: &[&str]| {
        let output = run_with(Path::new(app), dir, args, Some("1"), b"'outer prompt'\n");
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines = stdout.lines().filter(|line| !line.is_empty());
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(lines(&[]), ["inner\tnil", "\"outer prompt\""]);
    // Fino does not start programs on Windows.
    #[cfg(unix)]
    assert_eq!(
        lines(&[app]),
        [&format!("{app}\tnil"), "inner\tnil", "\"outer prompt\""]
    );

    // Only a built app reads the variable.
    let output = run_with(fino(), dir, &["main.luau"], Some("1"), b"'prompt'\n");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        "inner\t1"
    );
}

/// Prints what a file finds in `...`, for a run that does or does not pass it.
const VALUES: &str = r##"--!strict
local count = select("#", ...)
local ctx, argv = ...
print(count, type(ctx), if argv then table.concat(argv, "|") else "none")
"##;

#[test]
fn an_unmarked_script_receives_its_context_and_arguments() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let script = r#"--!strict
local ctx, argv = ...
print(require("@fino/fs").read(ctx, argv[1]))
"#;
    fs::write(dir.join("show.luau"), script).unwrap();
    fs::write(dir.join("note.txt"), "tea").unwrap();
    assert_output(&run(fino(), dir, &["check", "show.luau"], b""), b"");
    assert_output(
        &run_plain(fino(), dir, &["show.luau", "note.txt"], b""),
        b"tea\n",
    );

    fs::write(dir.join("values.luau"), VALUES).unwrap();
    let marked = format!("-- fino: script\n{VALUES}");
    fs::write(dir.join("marked.luau"), marked).unwrap();
    for file in ["values.luau", "marked.luau"] {
        assert_output(
            &run_plain(fino(), dir, &[file, "--help", "two words"], b""),
            b"2\ttable\t--help|two words\n",
        );
    }

    fs::write(
        dir.join("exit.luau"),
        r#"require("@fino/process").exit((...), 3, "stopped")"#,
    )
    .unwrap();
    let exit = run(fino(), dir, &["exit.luau"], b"");
    assert_eq!(exit.status.code(), Some(3), "{exit:?}");
    assert_eq!(exit.stderr, b"stopped\n");
}

#[test]
fn only_the_file_that_is_run_receives_values() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let exports = "return {main = function(_, argv) print('main', argv[1]) end, \
                   tasks = {report = function(_, argv) print('report', argv[1]) end}}";
    let module = format!("{VALUES}{exports}");
    fs::write(dir.join("module.luau"), &module).unwrap();
    fs::write(dir.join("module.lua"), &module).unwrap();
    fs::write(dir.join("entry.luau"), "require('./module.luau')").unwrap();
    fs::write(
        dir.join("values.test.luau"),
        format!("{VALUES}return {{passes = function() end}}"),
    )
    .unwrap();
    for (args, expected) in [
        (&["module.luau", "x"][..], "2\ttable\tx\nmain\tx\n"),
        (&["module.lua", "x"], "0\tnil\tnone\nmain\tx\n"),
        (&["entry.luau", "x"], "0\tnil\tnone\n"),
        (
            &["task", "module.luau", "report", "x"],
            "0\tnil\tnone\nreport\tx\n",
        ),
        (
            &["test", "values.test.luau"],
            "0\tnil\tnone\nPASS values.test.luau::passes\n1 passed, 0 failed, 0 suite errors\n",
        ),
    ] {
        assert_output(&run_plain(fino(), dir, args, b""), expected.as_bytes());
    }
}

#[test]
fn a_rust_host_loads_an_unmarked_file_without_values() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return {count = select('#', ...)}")?;
    let lua = Lua::new();
    let Entry::Module(exports) = fino::load_entry(&lua, &path)? else {
        panic!("an unmarked file is a module");
    };
    assert_eq!(exports.get::<u32>("count")?, 0);
    for bytecode in [false, true] {
        let built = fino::bundle::build(&path, bytecode).map_err(mlua::Error::runtime)?;
        // SAFETY: The payload came from the same Fino build in this test.
        let loaded = unsafe { fino::bundle::load(&lua, &built.payload) }?;
        assert_eq!(loaded.exports.get::<u32>("count")?, 0);
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn an_unmarked_script_receives_values_in_both_executable_formats() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("helper.luau"), VALUES).unwrap();
    fs::write(
        dir.join("entry.luau"),
        format!("{VALUES}require('./helper')"),
    )
    .unwrap();
    for flags in [&[][..], &["--bytecode"]] {
        let app = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let output = app.to_str().unwrap();
        let args = [&["build"][..], flags, &["entry.luau", "-o", output]].concat();
        assert_output(&run(fino(), dir, &args, b""), b"");
        assert_output(
            &run_plain(&app, dir, &["--help", "x"], b""),
            b"2\ttable\t--help|x\n0\tnil\tnone\n",
        );
        fs::remove_file(app).unwrap();
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn an_executable_loads_and_fails_like_its_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // `main` loads the file that is running, this time as a module with
    // globals of its own.
    fs::write(
        dir.join("again.luau"),
        format!(
            "{VALUES}seen = (seen or 0) + 1\nprint('seen', seen)\n\
             return {{main = function() require('./back').load() end}}"
        ),
    )
    .unwrap();
    fs::write(
        dir.join("back.luau"),
        "return {load = function() return require('./again') end}",
    )
    .unwrap();
    fs::write(dir.join("cycle.luau"), "require('./cycle_back')").unwrap();
    fs::write(dir.join("cycle_back.luau"), "return require('./cycle')").unwrap();
    fs::write(
        dir.join("fails.luau"),
        "local function inner()\n    error('stop')\nend\ninner()\nprint('after')",
    )
    .unwrap();
    let check = |program: &Path, prefix: &str| {
        let run_file = |name: &str| {
            if prefix.is_empty() {
                run_plain(program, dir, &[&format!("{name}.luau"), "x"], b"")
            } else {
                let app = format!("{prefix}{name}{}", std::env::consts::EXE_SUFFIX);
                run_plain(&dir.join(app), dir, &["x"], b"")
            }
        };
        assert_output(
            &run_file("again"),
            b"2\ttable\tx\nseen\t1\n0\tnil\tnone\nseen\t1\n",
        );
        for (name, texts) in [
            ("cycle", &["cyclic import: "][..]),
            // The traceback names every line that led to the error.
            (
                "fails",
                &[
                    "fails.luau:2: stop",
                    "fails.luau:2: in function 'inner'",
                    "fails.luau:4: in function",
                ],
            ),
        ] {
            let output = run_file(name);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let error = String::from_utf8_lossy(&output.stderr);
            for text in texts {
                assert!(error.contains(text), "{text:?} is not in {error}");
            }
        }
    };
    check(fino(), "");
    for (prefix, flags) in [("source-", &[][..]), ("bytecode-", &["--bytecode"])] {
        for name in ["again", "cycle", "fails"] {
            let app = format!("{prefix}{name}{}", std::env::consts::EXE_SUFFIX);
            let file = format!("{name}.luau");
            let args = [&["build"][..], flags, &[&file, "-o", &app]].concat();
            assert_output(&run(fino(), dir, &args, b""), b"");
        }
        check(fino(), prefix);
    }
}
