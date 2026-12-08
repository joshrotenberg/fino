use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Arc, Mutex},
};

use fino::mlua::{Function, Lua, LuaString, Table};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-summary/main.clj")
}

fn fino(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("start fino")
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    output.stdout
}

#[test]
fn the_same_directory_task_runs_from_cli_and_embedded_rust() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("data");
    fs::create_dir(&data)?;
    // Create entries out of display order.
    fs::write(data.join("z.txt"), "héllo")?;
    fs::write(data.join("a notes.txt"), b"one two\r\n\nlast")?;
    fs::write(data.join("empty.txt"), [])?;
    fs::create_dir(data.join("nested"))?;
    fs::write(data.join("nested/ignored"), "nine words never counted")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("z.txt", data.join("alias"))?;

    let script = script();
    let script_path = script.to_str().unwrap();
    assert!(success(fino(dir.path(), &["check", script_path])).is_empty());
    let directory = data.to_str().unwrap();
    let cli = success(fino(dir.path(), &[script_path, directory]));
    let first = data.join("a notes.txt");
    let empty = data.join("empty.txt");
    let last = data.join("z.txt");
    let expected = format!(
        "{}: 14 bytes, 3 lines, 3 words\n{}: 0 bytes, 0 lines, 0 words\n{}: 6 bytes, 1 lines, 1 words\nTOTAL: 20 bytes, 4 lines, 4 words\n",
        first.display(),
        empty.display(),
        last.display()
    );
    assert_eq!(cli, expected.as_bytes());

    // The host owns the VM and captures the report through ctx.io.
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    let output = Arc::new(Mutex::new(Vec::new()));
    let captured = output.clone();
    let io = lua.create_table()?;
    io.raw_set(
        "write-line",
        lua.create_function(move |_, text: LuaString| {
            let mut out = captured.lock().unwrap();
            out.extend_from_slice(&text.as_bytes());
            out.push(b'\n');
            Ok(())
        })?,
    )?;

    ctx.raw_set("io", io)?;
    let exports = fino::load_module(&lua, &script)?;
    assert!(output.lock().unwrap().is_empty(), "import printed a report");
    let main: Function = exports.raw_get("main")?;
    let workspace: Table = main.call((ctx, lua.create_sequence_from([directory])?))?;
    assert_eq!(*output.lock().unwrap(), cli);

    let rows: Table = workspace.raw_get("files")?;
    let first_row: Table = rows.raw_get(1)?;
    first_row.raw_set("words", 8)?;
    let refresh: Function = workspace.raw_get("refresh")?;
    let refreshed: Table = refresh.call(())?;
    assert_eq!(refreshed, workspace);
    assert_eq!(workspace.raw_get::<u32>("words")?, 9);
    Ok(())
}

#[test]
fn tasks_keep_explicit_files_in_order_and_fail_before_printing() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("empty"))?;
    fs::write(dir.path().join("a"), "one")?;
    fs::write(dir.path().join("z"), "two words\n")?;
    let script = script();
    let script = script.to_str().unwrap();
    assert_eq!(
        success(fino(dir.path(), &[script, "empty"])),
        b"TOTAL: 0 bytes, 0 lines, 0 words\n"
    );
    let args = ["task", script, "report"];
    let task = |files: &[&str]| fino(dir.path(), &[args.as_slice(), files].concat());
    assert_eq!(success(task(&["a"])), b"a: 3 bytes, 1 lines, 1 words\n");
    assert_eq!(
        success(task(&["z", "a", "z"])),
        b"z: 10 bytes, 1 lines, 2 words\na: 3 bytes, 1 lines, 1 words\nz: 10 bytes, 1 lines, 2 words\nTOTAL: 23 bytes, 3 lines, 5 words\n"
    );
    let failed_directory = fino(dir.path(), &[script, "missing"]);
    assert!(!failed_directory.status.success());
    assert!(failed_directory.stdout.is_empty(), "{failed_directory:?}");
    assert!(String::from_utf8_lossy(&failed_directory.stderr).contains("fs.list \"missing\""));
    let failed = task(&["a", "missing"]);
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("fs.read \"missing\""));
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_summary_reports_stdout_failure() -> std::io::Result<()> {
    use std::{os::fd::OwnedFd, os::unix::net::UnixStream, process::Stdio};

    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("file.txt"), "one")?;
    let (reader, writer) = UnixStream::pair()?;
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(script())
        .arg(dir.path())
        .stdout(Stdio::from(OwnedFd::from(writer)))
        .stderr(Stdio::piped())
        .output()?;
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("stdout:"));
    Ok(())
}
