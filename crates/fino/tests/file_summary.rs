use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Arc, Mutex},
};

use fino::mlua::{Function, Lua, LuaString, Table};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-summary/main.luau")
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

fn reporting_context(lua: &Lua) -> fino::mlua::Result<(Table, Arc<Mutex<Vec<u8>>>)> {
    let ctx = lua.create_table()?;
    ctx.raw_set("fs", fino::disk_filesystem(lua)?)?;
    ctx.raw_set("path", fino::native_paths(lua)?)?;
    let output = Arc::new(Mutex::new(Vec::new()));
    let io = lua.create_table()?;
    for (name, ending) in [("write", b"".as_slice()), ("write_line", b"\n")] {
        let captured = output.clone();
        io.raw_set(
            name,
            lua.create_function(move |_, text: LuaString| {
                let mut out = captured.lock().unwrap();
                out.extend_from_slice(&text.as_bytes());
                out.extend_from_slice(ending);
                Ok(())
            })?,
        )?;
    }
    ctx.raw_set("io", io)?;
    Ok((ctx, output))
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
    let (ctx, output) = reporting_context(&lua)?;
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
fn recursive_globs_give_the_same_cli_and_embedded_report() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("data");
    fs::create_dir_all(data.join("area/deeper"))?;
    fs::create_dir(data.join("directory.txt"))?;
    fs::write(data.join("z.txt"), "héllo")?;
    fs::write(data.join("a notes.txt"), b"one two\r\n\nlast")?;
    fs::write(data.join("area/.hidden.txt"), [])?;
    fs::write(data.join("area/deeper/b.txt"), b"word\n")?;
    fs::write(data.join("area/ignored.csv"), b"not selected")?;
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        fs::write(
            data.join(OsStr::from_bytes(b"invalid-\xff.txt")),
            b"not representable",
        )?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink("z.txt", data.join("alias.txt"))?;
        symlink("area", data.join("alias-dir"))?;
        symlink("..", data.join("area/loop"))?;
    }

    let module_path = script();
    let script_path = module_path.with_file_name("report.luau");
    let directory = data.to_str().unwrap();
    let pattern = "**/*.txt";
    for source in [&module_path, &script_path] {
        assert!(success(fino(dir.path(), &["check", source.to_str().unwrap()])).is_empty());
    }
    let command =
        |entry: &[&str], pattern: &str| fino(dir.path(), &[entry, &[directory, pattern]].concat());
    let named_entry = ["task", module_path.to_str().unwrap(), "glob"];
    let script_entry = [script_path.to_str().unwrap()];
    let first = data.join("a notes.txt");
    let hidden = data.join("area").join(".hidden.txt");
    let nested = data.join("area").join("deeper").join("b.txt");
    let last = data.join("z.txt");
    let expected = format!(
        "{}: 14 bytes, 3 lines, 3 words\n{}: 0 bytes, 0 lines, 0 words\n{}: 5 bytes, 1 lines, 1 words\n{}: 6 bytes, 1 lines, 1 words\nTOTAL: 25 bytes, 5 lines, 5 words\n",
        first.display(),
        hidden.display(),
        nested.display(),
        last.display()
    );
    for entry in [named_entry.as_slice(), script_entry.as_slice()] {
        assert_eq!(success(command(entry, pattern)), expected.as_bytes());
        let invalid = command(entry, "../*.txt");
        assert!(!invalid.status.success(), "{invalid:?}");
        assert!(invalid.stdout.is_empty(), "{invalid:?}");
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("fs.glob pattern"));
    }

    let duplicate_stars = success(command(&script_entry, "**/**/[ab]*.txt"));
    assert_eq!(
        String::from_utf8_lossy(&duplicate_stars),
        format!(
            "{}: 14 bytes, 3 lines, 3 words\n{}: 5 bytes, 1 lines, 1 words\nTOTAL: 19 bytes, 4 lines, 4 words\n",
            first.display(),
            nested.display()
        )
    );
    let flat = success(command(&script_entry, "*.txt"));
    assert_eq!(
        String::from_utf8_lossy(&flat),
        format!(
            "{}: 14 bytes, 3 lines, 3 words\n{}: 6 bytes, 1 lines, 1 words\nTOTAL: 20 bytes, 4 lines, 4 words\n",
            first.display(),
            last.display()
        )
    );
    assert_eq!(
        success(command(&script_entry, "z.txt/**")),
        b"TOTAL: 0 bytes, 0 lines, 0 words\n"
    );
    assert_eq!(
        success(command(&script_entry, "area/deeper/**")),
        format!("{}: 5 bytes, 1 lines, 1 words\n", nested.display()).as_bytes()
    );

    let lua = Lua::new();
    let (ctx, output) = reporting_context(&lua)?;
    let exports = fino::load_module(&lua, &module_path)?;
    let named_glob: Function = exports.raw_get::<Table>("tasks")?.raw_get("glob")?;
    let fino::Entry::Script(script_glob) = fino::load_entry(&lua, &script_path)? else {
        panic!("expected top-level Luau entry");
    };
    assert!(output.lock().unwrap().is_empty());
    for entry in [named_glob, script_glob] {
        let argv = lua.create_sequence_from([directory, pattern])?;
        let workspace: Table = entry.call((&ctx, argv))?;
        assert_eq!(workspace.raw_get::<Table>("files")?.raw_len(), 4);
        assert_eq!(workspace.raw_get::<u32>("bytes")?, 25);
        assert_eq!(
            std::mem::take(&mut *output.lock().unwrap()),
            expected.as_bytes()
        );
    }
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

#[test]
fn the_task_and_script_write_the_same_csv_from_cli_and_rust() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("data");
    fs::create_dir_all(data.join("notes"))?;
    #[cfg(unix)]
    let first = data.join("a,\"quoted\"\nnotes.txt");
    #[cfg(not(unix))]
    let first = data.join("a, notes.txt");
    let second = data.join("notes").join("more.txt");
    fs::write(&first, "one two\n")?;
    fs::write(&second, "three")?;
    fs::write(data.join("ignored.csv"), "not selected")?;
    let expected = format!(
        "\"file\",\"bytes\",\"lines\",\"words\"\r\n\"{}\",\"8\",\"1\",\"2\"\r\n\"{}\",\"5\",\"1\",\"1\"\r\n\"TOTAL\",\"13\",\"2\",\"3\"\r\n",
        first.display().to_string().replace('"', "\"\""),
        second.display().to_string().replace('"', "\"\"")
    );

    let module_path = script();
    let script_path = module_path.with_file_name("report.luau");
    let directory = data.to_str().unwrap();
    let glob = "**/*.txt";
    let named_args = [
        "task",
        module_path.to_str().unwrap(),
        "csv",
        directory,
        glob,
    ];
    let script_args = [script_path.to_str().unwrap(), "--csv", directory, glob];
    for args in [named_args.as_slice(), script_args.as_slice()] {
        assert_eq!(success(fino(dir.path(), args)), expected.as_bytes());
    }

    let lua = Lua::new();
    let (ctx, output) = reporting_context(&lua)?;
    let module = fino::load_module(&lua, &module_path)?;
    let named_csv: Function = module.raw_get::<Table>("tasks")?.raw_get("csv")?;
    let fino::Entry::Script(script_csv) = fino::load_entry(&lua, &script_path)? else {
        panic!("expected top-level Luau entry");
    };
    for (entry, args) in [
        (named_csv, &named_args[3..]),
        (script_csv, &script_args[1..]),
    ] {
        let argv = lua.create_sequence_from(args.iter().copied())?;
        let workspace: Table = entry.call((&ctx, argv))?;
        assert_eq!(workspace.raw_get::<u32>("bytes")?, 13);
        assert_eq!(workspace.raw_get::<Table>("files")?.raw_len(), 2);
        assert_eq!(
            std::mem::take(&mut *output.lock().unwrap()),
            expected.as_bytes()
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_summary_ends_quietly_when_stdout_is_closed() -> std::io::Result<()> {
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
    assert_eq!(output.status.code(), Some(141), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn file_summary_reports_stdout_failure() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("file.txt"), "one")?;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(script())
        .arg(dir.path())
        .stdout(fs::File::options().write(true).open("/dev/full")?)
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("stdout:"));
    Ok(())
}
