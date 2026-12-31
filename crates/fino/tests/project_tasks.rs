use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

fn assert_success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

fn assert_error(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(message), "{error}");
}

#[test]
fn run_and_watch_show_scoped_help_before_discovering_a_manifest() {
    let dir = tempfile::tempdir().unwrap();
    for command in ["run", "watch"] {
        let usage = format!(
            "Usage: fino tasks {command} NAME [ARG ...]\n       fino tasks -- {command} {{--help|-h}} [ARG ...]\n"
        );
        for flag in ["--help", "-h"] {
            let output = run(dir.path(), &["tasks", command, flag]);
            assert_success(&output);
            assert_eq!(output.stdout, usage.as_bytes());
        }
        for args in [&["tasks", command][..], &["tasks", command, ""]] {
            let output = run(dir.path(), args);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert_eq!(output.stderr, usage.as_bytes());
        }
    }
}

#[test]
fn help_name_escape_and_literal_dash_task_forward_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("fino.toml"),
        r#"
version = 1
[tasks."--"]
file = "echo.luau"
task = "dash"
[tasks."--help"]
file = "echo.luau"
task = "long"
[tasks."-h"]
file = "echo.luau"
task = "short"
"#,
    )
    .unwrap();
    fs::write(
        root.join("echo.luau"),
        r#"
local function echo(name)
    return function(_, args) print(name .. ":" .. table.concat(args, "|")) end
end
return {tasks = {dash = echo("dash"), long = echo("long"), short = echo("short")}}
"#,
    )
    .unwrap();
    for (args, expected) in [
        (&["run", "--"][..], "dash:\n"),
        (
            &["run", "--", "report", "--help", "--", ""],
            "dash:report|--help|--|\n",
        ),
        (&["run", "--", "--"], "dash:--\n"),
        (&["run", "--", "--help"], "dash:--help\n"),
        (&["run", "--", "-h", "--help", ""], "dash:-h|--help|\n"),
        (&["--", "run", "--help"], "long:\n"),
        (&["--", "run", "-h", "--help", ""], "short:--help|\n"),
        (
            &["run", "--help", "-h", "--", "two words", ""],
            "long:-h|--|two words|\n",
        ),
        (&["run", "-h", "--help"], "short:--help\n"),
    ] {
        let output = run(root, &[&["tasks"][..], args].concat());
        assert_success(&output);
        assert_eq!(lf(&output.stdout), expected.as_bytes());
    }
}

#[test]
fn listing_reads_the_nearest_manifest_without_loading_task_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("fino.toml"),
        "version = 1\n[tasks.parent]\nfile = 'parent.luau'\n",
    )
    .unwrap();
    let project = root.join("child project");
    let nested = project.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        project.join("fino.toml"),
        r#"version = 1
[tasks.missing]
file = 'missing.luau'
[tasks.broken]
file = 'broken.luau'
description = """Only metadata
fake task\u001b[31m\u2028end"""
"#,
    )
    .unwrap();
    fs::write(project.join("broken.luau"), "(").unwrap();

    let listed = run(&nested, &["tasks"]);
    assert_success(&listed);
    assert_eq!(
        listed.stdout,
        b"broken\tOnly metadata\\nfake task\\u{1b}[31m\\u{2028}end\nmissing\n"
    );
    let direct = run(&nested, &["tasks", "run", "missing"]);
    assert_error(&direct, "missing.luau");

    fs::write(
        project.join("fino.toml"),
        b"version = 1\nbroken = \"\x1b[31m\"",
    )
    .unwrap();
    let invalid = run(&nested, &["tasks"]);
    assert_error(&invalid, "child project");
    assert_error(&invalid, "TOML parse error at line 2");
    assert!(!invalid.stderr.contains(&0x1b), "{invalid:?}");
    assert!(invalid.stdout.is_empty(), "{invalid:?}");

    fs::write(
        project.join("fino.toml"),
        r#"version = 1
"bad\nphantom" = 1
[tasks]
"#,
    )
    .unwrap();
    let invalid = run(&nested, &["tasks"]);
    assert_error(&invalid, "unknown field");
    assert_error(&invalid, "bad\\nphantom");
    assert_eq!(invalid.stderr.split(|&byte| byte == b'\n').count(), 2);
    assert!(invalid.stdout.is_empty(), "{invalid:?}");

    fs::write(
        project.join("fino.toml"),
        r#"version = 1
[tasks."bad\u001b"]
file = 'broken.luau'
"#,
    )
    .unwrap();
    let invalid = run(&nested, &["tasks"]);
    assert_error(
        &invalid,
        "name must be nonempty and contain no control characters",
    );
    assert!(!invalid.stderr.contains(&0x1b), "{invalid:?}");
}

#[test]
fn runs_script_and_module_dependencies_in_order_and_once_from_a_subdirectory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/project-tasks");
    for file in ["fino.toml", "verify.luau", "report.luau"] {
        fs::copy(demo.join(file), dir.join(file)).unwrap();
    }
    let nested = dir.join("nested");
    fs::create_dir(&nested).unwrap();
    let listed = run(&nested, &["tasks"]);
    assert_success(&listed);
    assert_eq!(
        listed.stdout,
        b"check\tRead the manifest from Luau.\ncount\tCount manifest lines from a Luau module.\nreport\tRun the check and line count, then report.\n"
    );

    let output = run(
        &nested,
        &["tasks", "run", "report", "--help", "--", "two words"],
    );
    assert_success(&output);
    let lines = fs::read_to_string(dir.join("fino.toml"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("Luau read fino.toml\nLuau counted {lines} lines\n--help|--|two words\n")
    );
}

#[test]
fn task_files_resolve_parents_against_the_manifest_and_reject_absolute_paths() {
    use toml_writer::TomlWrite;

    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let caller = project.join("nested");
    fs::create_dir_all(&caller).unwrap();

    let entry = temp.path().join("outside.luau");
    fs::write(&entry, "-- fino: script\nprint('manifest parent')").unwrap();
    fs::write(
        project.join("outside.luau"),
        "-- fino: script\nprint('caller parent')",
    )
    .unwrap();
    fs::write(
        project.join("ready.luau"),
        "-- fino: script\nlocal ctx = ...\nctx.fs.write('ran', 'ready')",
    )
    .unwrap();

    let manifest = project.join("fino.toml");
    let marker = project.join("ran");
    let base = "version = 1\n[tasks.ready]\nfile = 'ready.luau'\n\
                [tasks.check]\ndepends = ['ready']\nfile = ";
    fs::write(&manifest, format!("{base}'../outside.luau'\n")).unwrap();

    let output = run(&caller, &["tasks", "run", "check"]);
    assert_success(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end_matches(['\r', '\n']),
        "manifest parent"
    );
    assert_eq!(fs::read_to_string(&marker).unwrap(), "ready");
    fs::remove_file(&marker).unwrap();

    let mut invalid = base.to_owned();
    let absolute_entry = entry.canonicalize().unwrap();
    invalid.value(absolute_entry.to_str().unwrap()).unwrap();
    fs::write(&manifest, invalid).unwrap();

    let output = run(&caller, &["tasks", "run", "check"]);
    assert_error(
        &output,
        "task \"check\": file must be a nonempty relative path",
    );
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!marker.try_exists().unwrap());
}

#[test]
fn rejects_missing_and_cyclic_dependencies_before_running_any_entry() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("ready.luau"), "-- fino: script\nprint('ran')").unwrap();
    let manifest = dir.join("fino.toml");
    let base = "version = 1\n[tasks.ready]\nfile = 'ready.luau'\n\
                [tasks.all]\ndepends = ['ready', 'next']\n";
    for (tail, expected) in [
        ("", "task \"all\" depends on unknown task \"next\""),
        (
            "[tasks.next]\ndepends = ['all']\n",
            "task dependency cycle: all -> next -> all",
        ),
    ] {
        fs::write(&manifest, format!("{base}{tail}")).unwrap();
        let output = run(dir, &["tasks", "run", "all"]);
        assert_error(&output, expected);
        assert!(output.stdout.is_empty(), "{output:?}");
    }
}

#[test]
fn a_failed_dependency_stops_later_initializers_and_groups_take_no_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.all]\ndepends = ['first', 'fail', 'later']\n\
         [tasks.first]\nfile = 'first.luau'\n[tasks.fail]\nfile = 'fail.luau'\n\
         [tasks.later]\nfile = 'later.luau'\n",
    )
    .unwrap();
    fs::write(
        dir.join("first.luau"),
        "-- fino: script\nlocal _, args = ...\nassert(#args == 0)\nprint('first')",
    )
    .unwrap();
    fs::write(
        dir.join("fail.luau"),
        "return {main = function()\n error(\"dependency broke\") end}",
    )
    .unwrap();
    fs::write(
        dir.join("later.luau"),
        "print(\"initializer\")\nreturn {main = function() print(\"later\") end}",
    )
    .unwrap();

    let unexpected_arg = run(dir, &["tasks", "run", "all", "arg"]);
    assert_error(
        &unexpected_arg,
        "project task group \"all\" takes no arguments",
    );
    assert!(unexpected_arg.stdout.is_empty(), "{unexpected_arg:?}");

    let failed = run(dir, &["tasks", "run", "all"]);
    assert_error(&failed, "project task \"fail\"");
    assert_error(&failed, "fail.luau:2: dependency broke");
    assert_eq!(lf(&failed.stdout), b"first\n");

    fs::write(dir.join("fail.luau"), "return {main = function() end}").unwrap();
    let success = run(dir, &["tasks", "run", "all"]);
    assert_success(&success);
    assert_eq!(lf(&success.stdout), b"first\ninitializer\nlater\n");
}

#[test]
fn a_plain_script_runs_once_for_each_task_that_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.first]\nfile = 'plain.luau'\n\
         [tasks.second]\nfile = 'plain.luau'\ndepends = ['first']\n\
         [tasks.named]\nfile = 'plain.luau'\ntask = 'named'\n",
    )
    .unwrap();
    fs::write(
        dir.join("plain.luau"),
        "local ctx, argv = ...\nprint(type(ctx), argv and #argv)",
    )
    .unwrap();

    let output = run(dir, &["tasks", "run", "second", "a", "b"]);
    assert_success(&output);
    assert_eq!(lf(&output.stdout), b"table\t0\ntable\t2\n");

    // A named task is an export, so its file is a module.
    let named = run(dir, &["tasks", "run", "named"]);
    assert_error(&named, "project task \"named\"");
    assert_error(
        &named,
        "plain.luau: no task \"named\", because the file returned nothing",
    );
    assert_error(&named, "in fino.toml, remove `task`");
    assert_eq!(lf(&named.stdout), b"nil\tnil\n");
}

/// Prints what it finds in `...` whenever its chunk runs.
const TOOL: &str = r#"local ctx, argv = ...
print("load", type(ctx), argv and table.concat(argv, "|"))
return {main = function(_, given) print("main", table.concat(given, "|")) end}"#;

fn tool_project(dir: &Path) {
    for (name, source) in [
        ("tool", TOOL),
        ("shared", "return {}"),
        ("before", "require('./shared').tool = require('./tool')"),
        (
            "after",
            "print('same', require('./tool') == require('./shared').tool)",
        ),
        ("cycle", "require('./back')"),
        ("back", "return require('./cycle')"),
    ] {
        fs::write(dir.join(format!("{name}.luau")), source).unwrap();
    }
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.before]\nfile = 'before.luau'\n\
         [tasks.required]\nfile = 'tool.luau'\ndepends = ['before']\n\
         [tasks.after]\nfile = 'after.luau'\ndepends = ['required']\n\
         [tasks.a]\nfile = 'tool.luau'\n\
         [tasks.b]\nfile = 'tool.luau'\ndepends = ['a']\n\
         [tasks.load]\nfile = 'before.luau'\ndepends = ['a']\n\
         [tasks.cycle]\nfile = 'cycle.luau'\n",
    )
    .unwrap();
}

#[test]
fn a_task_script_that_returns_a_table_gets_the_values_of_its_own_run() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    tool_project(dir);

    // Another task has already loaded the file as a module.
    let required = run(dir, &["tasks", "run", "required", "x", "y"]);
    assert_success(&required);
    assert_eq!(
        lf(&required.stdout),
        b"load\tnil\tnil\nload\ttable\tx|y\nmain\tx|y\n"
    );
    // Another task has already run the file.
    let twice = run(dir, &["tasks", "run", "b", "x"]);
    assert_success(&twice);
    assert_eq!(
        lf(&twice.stdout),
        b"load\ttable\t\nmain\t\nload\ttable\tx\nmain\tx\n"
    );
}

#[test]
fn a_run_leaves_the_module_of_its_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    tool_project(dir);

    // A later `require` gets the table that the first one got.
    let after = run(dir, &["tasks", "run", "after"]);
    assert_success(&after);
    assert_eq!(
        lf(&after.stdout),
        b"load\tnil\tnil\nload\ttable\t\nmain\t\nsame\ttrue\n"
    );
    // The first `require` after a run loads the module, without values.
    let load = run(dir, &["tasks", "run", "load"]);
    assert_success(&load);
    assert_eq!(lf(&load.stdout), b"load\ttable\t\nmain\t\nload\tnil\tnil\n");

    let cycle = run(dir, &["tasks", "run", "cycle"]);
    assert_error(&cycle, "cyclic import: ");
}
