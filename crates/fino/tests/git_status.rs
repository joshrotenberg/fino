#![cfg(unix)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use fino::mlua::{Function, Lua, LuaString, Table};

const GIT_ARGS: &[&str] = &[
    "git",
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=all",
    "--renames",
];

const REPORT: &[u8] = b"./\n  ? loose\n  .M tracked\ndest/\n  R. dest/new%20file <- src/old%20file\nnotes/\n  ? notes/percent%25\n  ? notes/two%0Alines\n";

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn git_environment() -> BTreeMap<String, Option<&'static str>> {
    let mut env = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .filter(|name| name.starts_with("GIT_"))
        .map(|name| (name, None))
        .collect::<BTreeMap<_, _>>();
    env.insert("GIT_CONFIG_GLOBAL".into(), Some("/dev/null"));
    env.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1"));
    env
}

fn isolate_git(command: &mut Command) -> &mut Command {
    for (name, value) in git_environment() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command
}

fn git(root: &Path, args: &[&str]) -> std::io::Result<()> {
    let result = isolate_git(&mut Command::new("git"))
        .current_dir(root)
        .args(args)
        .output()?;
    assert!(result.status.success(), "git {args:?}: {result:?}");
    Ok(())
}

fn git_fixture(root: &Path) -> std::io::Result<()> {
    git(root, &["init", "-q", "--template="])?;
    for directory in ["src", "dest", "notes"] {
        fs::create_dir(root.join(directory))?;
    }
    fs::write(root.join("src/old file"), "tracked\n")?;
    fs::write(root.join("tracked"), "original\n")?;
    git(root, &["add", "--", "src/old file", "tracked"])?;
    git(
        root,
        &[
            "-c",
            "user.name=Fino test",
            "-c",
            "user.email=fino@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "baseline",
        ],
    )?;
    fs::write(root.join("tracked"), "modified\n")?;
    git(root, &["mv", "--", "src/old file", "dest/new file"])?;
    for filename in ["loose", "notes/two\nlines", "notes/percent%"] {
        fs::write(root.join(filename), "untracked\n")?;
    }
    Ok(())
}

fn capture_output(lua: &Lua, ctx: &Table) -> fino::mlua::Result<Rc<RefCell<Vec<u8>>>> {
    let bytes = Rc::new(RefCell::new(Vec::new()));
    let capture = Rc::clone(&bytes);
    let io = lua.create_table()?;
    io.raw_set(
        "write-line",
        lua.create_function(move |_, line: LuaString| {
            let mut output = capture.borrow_mut();
            output.extend_from_slice(line.as_bytes().as_ref());
            output.push(b'\n');
            Ok(())
        })?,
    )?;
    ctx.raw_set("io", io)?;
    Ok(bytes)
}

fn assert_invocation(argv: &Table, options: &Table, cwd: &Path) -> fino::mlua::Result<()> {
    let args = argv
        .sequence_values::<String>()
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(args, GIT_ARGS);
    assert_eq!(Path::new(&options.raw_get::<String>("cwd")?), cwd);
    Ok(())
}

#[test]
fn cli_embedded_and_replay_reports_agree_byte_for_byte() -> fino::mlua::Result<()> {
    let repo = tempfile::tempdir()?;
    git_fixture(repo.path())?;
    let entry = examples().join("git-status/main.clj");
    let root = repo.path().to_str().unwrap();
    let cli = isolate_git(&mut Command::new(env!("CARGO_BIN_EXE_fino")))
        .arg("task")
        .arg(&entry)
        .args(["status", root])
        .output()?;
    assert!(cli.status.success(), "{cli:?}");
    assert!(cli.stderr.is_empty(), "{cli:?}");
    assert_eq!(cli.stdout, REPORT);

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, fino::InterruptHandle::default())?;
    let process: Table = ctx.raw_get("process")?;
    let run: Function = process.raw_get("run")?;
    let recording = lua.create_table()?;
    let captured = recording.clone();
    let cwd = repo.path().to_path_buf();
    let env = lua.create_table()?;
    for (name, value) in git_environment() {
        match value {
            Some(value) => env.raw_set(name, value)?,
            None => env.raw_set(name, false)?,
        }
    }
    process.raw_set(
        "run",
        lua.create_function(move |_, (argv, options): (Table, Table)| {
            assert_invocation(&argv, &options, &cwd)?;
            options.raw_set("env", &env)?;
            let result: Table = run.call((argv, options))?;
            captured.raw_set("result", &result)?;
            Ok(result)
        })?,
    )?;
    let host_output = capture_output(&lua, &ctx)?;
    let main: Function = fino::load_module(&lua, &entry)?.raw_get("main")?;
    let argv = lua.create_sequence_from([root])?;
    let original: Table = main.call((ctx, &argv))?;
    assert_eq!(*host_output.borrow(), cli.stdout);

    let replay = lua.create_table()?;
    let process = lua.create_table()?;
    let cwd = repo.path().to_path_buf();
    let captured = recording.clone();
    process.raw_set(
        "run",
        lua.create_function(move |_, (argv, options): (Table, Table)| {
            assert_invocation(&argv, &options, &cwd)?;
            captured.raw_get::<Table>("result")
        })?,
    )?;
    replay.raw_set("process", process)?;
    let replay_output = capture_output(&lua, &replay)?;
    let workspace: Table = main.call((replay, &argv))?;
    assert_eq!(*replay_output.borrow(), cli.stdout);

    for workspace in [original, workspace.clone()] {
        let groups: Table = workspace.raw_get("groups")?;
        let renamed = groups.raw_get::<Table>("dest")?.raw_get::<Table>(1)?;
        let notes = groups
            .raw_get::<Table>("notes")?
            .sequence_values::<Table>()
            .map(|row| row?.raw_get::<String>("path"))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(renamed.raw_get::<String>("path")?, "dest/new file");
        assert_eq!(renamed.raw_get::<String>("from")?, "src/old file");
        assert!(notes.iter().any(|path| path == "notes/two\nlines"));
    }

    let result: Table = recording.raw_get("result")?;
    let groups: Table = workspace.raw_get("groups")?;
    let refresh: Function = workspace.raw_get("refresh")?;
    for (stdout, message) in [
        (
            "2 R. N... 100644 100644 100644 a b R100 new\0",
            "missing Git rename source",
        ),
        ("1        path\0", "malformed Git status record"),
        (
            "1 .M NCMU 100644 100644 100644 a b path\0",
            "invalid Git submodule state",
        ),
        (
            "2 R. N... 100644 100644 100644 a b R101 new\0old\0",
            "invalid Git rename score",
        ),
    ] {
        result.raw_set("stdout", stdout)?;
        let err = refresh.call::<Table>(()).unwrap_err().to_string();
        assert!(err.contains(message), "{err}");
        assert!(groups.equals(&workspace.raw_get::<Table>("groups")?)?);
    }
    let format: Function = workspace.raw_get("format")?;
    let formatted: String = format.call(())?;
    assert_eq!(formatted.as_bytes(), REPORT.strip_suffix(b"\n").unwrap());
    Ok(())
}

#[test]
fn checker_points_to_the_bad_pipeline_argument_without_running_git() -> std::io::Result<()> {
    let project = tempfile::tempdir()?;
    for (directory, filenames) in [
        ("git-status", ["main.clj", "status.luau"]),
        ("line-total", ["flow.clj", "append-stage.clj"]),
    ] {
        let destination = project.path().join(directory);
        fs::create_dir(&destination)?;
        for filename in filenames {
            fs::copy(
                examples().join(directory).join(filename),
                destination.join(filename),
            )?;
        }
    }

    let bin = project.path().join("bin");
    fs::create_dir(&bin)?;
    let git = bin.join("git");
    fs::write(
        &git,
        "#!/bin/sh\nprintf called > \"$FINO_TEST_GIT_MARKER\"\nexit 97\n",
    )?;
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755))?;
    let marker = project.path().join("git-called");
    let search = std::env::var_os("PATH").unwrap_or_default();
    let search = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&search)))
        .map_err(std::io::Error::other)?;
    let entry = project.path().join("git-status/main.clj");
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .arg("check")
            .arg(&entry)
            .env("PATH", &search)
            .env("FINO_TEST_GIT_MARKER", &marker)
            .output()
    };
    let valid = check()?;
    assert!(valid.status.success(), "{valid:?}");
    assert!(valid.stderr.is_empty(), "{valid:?}");
    assert!(!marker.exists());

    let bad = fs::read_to_string(&entry)?.replace("(->> result.stdout", "(->> 42");
    let (line_number, line) = bad
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("(->> 42"))
        .unwrap();
    let column = line.find("42").unwrap() + 1;
    fs::write(&entry, &bad)?;
    let invalid = check()?;
    let diagnostic = String::from_utf8_lossy(&invalid.stderr);
    assert!(!invalid.status.success(), "{invalid:?}");
    assert!(
        diagnostic.contains(&format!("main.clj:{}:{column}:", line_number + 1)),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("TypeError: Expected this to be 'string', but got 'number'"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains(line.trim()), "{diagnostic}");
    assert!(!marker.exists());
    Ok(())
}
