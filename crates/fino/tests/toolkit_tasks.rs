use std::{
    env::consts::EXE_SUFFIX,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use fino::mlua::{Function, Lua, LuaString, Table};
use serde_json::{Value, json};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[path = "support/relocation.rs"]
mod relocation;

fn task_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/toolkit-tasks.luau")
}

fn copy_task_sources(dest: &Path) -> io::Result<()> {
    let entry = task_file();
    let sources = entry.parent().unwrap();
    fs::copy(&entry, dest.join("tasks.luau"))?;
    fs::create_dir(dest.join("file-summary"))?;
    for file in ["file-summary/main.luau", "file-summary/types.luau"] {
        fs::copy(sources.join(file), dest.join(file))?;
    }
    Ok(())
}

fn data(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join("sample");
    fs::create_dir(&dir)?;
    fs::write(dir.join("notes.txt"), "one two\n")?;
    fs::write(dir.join("more.txt"), "three")?;
    fs::create_dir(dir.join("nested"))?;
    fs::write(dir.join("nested/ignored.txt"), "ignored")?;
    Ok(dir)
}

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fino"));
    cmd.current_dir(root);
    cmd
}

fn report_json(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("one JSON document")
}

fn report(dir: &Path) -> Value {
    json!({
        "files": [
            {"file": dir.join("more.txt"), "bytes": 5, "lines": 1, "words": 1},
            {"file": dir.join("notes.txt"), "bytes": 8, "lines": 1, "words": 2},
        ],
        "totals": {"bytes": 13, "lines": 2, "words": 3},
    })
}

#[test]
fn selects_tasks_and_forwards_literal_arguments() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    data(root.path())?;
    let script = task_file();
    let run_task = |task: &str, args: &[&str]| {
        cli(root.path())
            .arg("task")
            .arg(&script)
            .arg(task)
            .args(args)
            .output()
    };

    let checked = cli(root.path()).arg("check").arg(&script).output()?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");

    let sample = Path::new("sample");
    assert_eq!(
        report_json(run_task("files", &["sample"])?),
        json!([sample.join("more.txt"), sample.join("notes.txt")]),
    );
    fs::write(root.path().join("--help"), "one")?;
    fs::write(root.path().join("--"), "two words")?;
    let literal = report_json(run_task("stats", &["--help", "--"])?);
    assert_eq!(literal["files"][0]["file"], "--help");
    assert_eq!(literal["files"][1]["file"], "--");
    assert_eq!(
        literal["totals"],
        json!({"bytes": 12, "lines": 2, "words": 3})
    );
    assert_eq!(
        report_json(run_task("report", &["sample"])?),
        report(sample)
    );
    assert_eq!(
        report_json(cli(root.path()).arg(&script).arg("sample").output()?),
        report(sample),
    );
    let blank = root.path().join("empty");
    fs::create_dir(&blank)?;
    assert_eq!(
        report_json(run_task("report", &["empty"])?),
        json!({"files": [], "totals": {"bytes": 0, "lines": 0, "words": 0}}),
    );

    for (name, argv, diagnostic) in [
        ("missing", &[][..], "missing function \"missing\""),
        ("files", &[][..], "files expects one directory"),
        (
            "stats",
            &["--help", "missing.txt"][..],
            "fs.read \"missing.txt\"",
        ),
        ("report", &["missing-dir"][..], "fs.list \"missing-dir\""),
    ] {
        let output = run_task(name, argv)?;
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
    Ok(())
}

#[test]
fn named_tasks_preserve_types_at_import() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    copy_task_sources(root.path())?;
    let doc = r#"--!strict
local tool = require("./tasks")
local types = require("./file-summary/types")
return {probe = function(ctx: types.Context)
    local paths = tool.tasks.files(ctx, {"sample"})
    local stats = tool.tasks.stats(ctx, paths)
    local report = tool.tasks.report(ctx, {"sample"})
    return string.upper(paths[1]) .. (stats.totals.bytes + report.totals.bytes)
end}"#;
    let entry = root.path().join("caller.luau");
    fs::write(&entry, doc)?;
    let check = || cli(root.path()).args(["check", "caller.luau"]).output();
    let accepted = check()?;
    assert!(accepted.status.success(), "{accepted:?}");
    assert!(accepted.stderr.is_empty(), "{accepted:?}");
    for (original, invalid) in [
        ("string.upper(paths[1])", "math.abs(paths[1])"),
        ("stats.totals.bytes", "string.upper(stats.totals.bytes)"),
        ("report.totals.bytes", "string.upper(report.totals.bytes)"),
    ] {
        fs::write(&entry, doc.replace(original, invalid))?;
        let rejected = check()?;
        assert!(!rejected.status.success(), "{rejected:?}");
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            error.contains(invalid) && error.contains("number"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn a_rust_host_calls_the_same_task_functions() -> fino::mlua::Result<()> {
    let root = tempfile::tempdir()?;
    let sample = data(root.path())?;
    let script = task_file();
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    let lines = lua.create_table()?;
    let sink = lines.clone();
    let output = lua.create_table()?;
    output.raw_set(
        "write_line",
        lua.create_function(move |_, line: LuaString| sink.raw_set(sink.raw_len() + 1, line))?,
    )?;
    ctx.raw_set("io", output)?;

    let exported = fino::load_module(&lua, &script)?;
    let tasks: Table = exported.raw_get("tasks")?;
    let list: Function = tasks.raw_get("files")?;
    let stats: Function = tasks.raw_get("stats")?;
    let named_report: Function = tasks.raw_get("report")?;
    let main: Function = exported.raw_get("main")?;
    let argv = lua.create_sequence_from([sample.to_str().unwrap()])?;
    let files: Table = list.call((&ctx, &argv))?;
    let only_stats: Table = stats.call((&ctx, &files))?;
    let composed: Table = named_report.call((&ctx, &argv))?;
    main.call::<Table>((&ctx, &argv))?;
    assert_eq!(
        composed
            .raw_get::<Table>("totals")?
            .raw_get::<u32>("bytes")?,
        13
    );
    assert_eq!(only_stats.raw_get::<Table>("files")?.raw_len(), 2);
    assert_eq!(lines.raw_len(), 4, "one document per task call");

    let direct = report_json(cli(root.path()).arg(script).arg(&sample).output()?);
    assert_eq!(direct, report(&sample));
    for index in [3, 4] {
        let line: LuaString = lines.raw_get(index)?;
        let embedded: Value = serde_json::from_slice(&line.as_bytes()).unwrap();
        assert_eq!(embedded, direct);
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn the_composed_task_runs_in_both_relocated_bundle_formats() -> io::Result<()> {
    let build = tempfile::tempdir()?;
    let install = tempfile::tempdir()?;
    let runner = build.path().join(format!("fino{EXE_SUFFIX}"));
    relocation::copy_runner(&runner)?;
    copy_task_sources(build.path())?;

    let mut apps = Vec::new();
    for (name, options) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}{EXE_SUFFIX}");
        let packed = Command::new(&runner)
            .current_dir(build.path())
            .env("PATH", "")
            .arg("build")
            .args(options)
            .args(["tasks.luau", "-o", &name])
            .output()?;
        assert!(packed.status.success(), "{packed:?}");
        let relocated = install.path().join(&name);
        fs::rename(build.path().join(&name), &relocated)?;
        apps.push(relocated);
    }
    build.close()?;
    data(install.path())?;
    let expected = report(Path::new("sample"));
    for app in apps {
        assert_eq!(
            report_json(
                Command::new(app)
                    .current_dir(install.path())
                    .env("PATH", "")
                    .arg("sample")
                    .output()?
            ),
            expected,
        );
    }
    Ok(())
}
