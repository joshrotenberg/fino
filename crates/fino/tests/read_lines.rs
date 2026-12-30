use std::{
    fs, io,
    process::{Command, Output},
};

use fino::mlua::{Function, Lua, LuaString, Table, Value};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[path = "support/relocation.rs"]
mod relocation;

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

const SCRIPT: &str = include_str!("../examples/read-lines/main.luau");
const DATA: &[u8] = b"alpha\r\n\nbeta\n";
const EXPECTED: &[u8] = b"alpha||beta\n";

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn checker_and_cli_use_the_shipped_module() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("main.luau");
    fs::write(&entry, SCRIPT)?;
    let fino = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(success(fino(&["check", "main.luau"])).is_empty());
    fs::write(dir.path().join("notes.txt"), DATA)?;
    assert_eq!(lf(&success(fino(&["main.luau", "notes.txt"]))), EXPECTED);

    let bad = SCRIPT.replace(
        "fs.read_lines(ctx, assert(argv[1], \"expected a file path\"))",
        "fs.read_lines(ctx, 42)",
    );
    fs::write(&entry, bad)?;
    let checked = fino(&["check", "main.luau"]);
    assert!(!checked.status.success(), "{checked:?}");
    let error = String::from_utf8_lossy(&checked.stderr);
    assert!(
        error.contains("main.luau:9:")
            && error.contains("fs.read_lines(ctx, 42)")
            && error.contains("number")
            && error.contains("string"),
        "{error}"
    );
    Ok(())
}

#[test]
fn the_same_module_reads_bytes_from_an_embedded_provider() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("main.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry)?;
    let ctx = lua.create_table()?;
    let provider = fino::filesystem(&lua, |path| match path {
        "mixed" => Ok(DATA.to_vec()),
        "empty" => Ok(vec![]),
        "blank" => Ok(b"\r\n".to_vec()),
        "bytes" => Ok(b"a\0\xff\nlast\r".to_vec()),
        "42" => panic!("invalid path reached the provider"),
        _ => Err(io::ErrorKind::NotFound.into()),
    })?;
    let raw_read: Function = provider.raw_get("read")?;
    for (input, message) in [
        (Value::Integer(42), "expects a string"),
        (
            Value::String(lua.create_string([0xff])?),
            "expects a UTF-8 path",
        ),
    ] {
        let error = raw_read.call::<Value>(input).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
    let standard = fino::standard_context(&lua, fino::InterruptHandle::default())?;
    assert!(standard.raw_get::<Value>("fs")?.is_nil());
    ctx.raw_set("fs", provider)?;
    let read: Function = exports.raw_get("read-input")?;
    for (path, expected) in [
        ("mixed", &[&b"alpha"[..], b"", b"beta"][..]),
        ("empty", &[][..]),
        ("blank", &[&b""[..]][..]),
        ("bytes", &[&b"a\0\xff"[..], b"last\r"][..]),
    ] {
        let lines: Table = read.call((&ctx, path))?;
        let values = lines
            .sequence_values::<LuaString>()
            .collect::<fino::mlua::Result<Vec<_>>>()?;
        assert_eq!(values.len(), expected.len(), "{path}");
        for (value, expected) in values.iter().zip(expected) {
            assert_eq!(value.as_bytes().as_ref(), *expected, "{path}");
        }
    }
    let err = read
        .call::<Table>((&ctx, "missing"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("fs.read \"missing\""), "{err}");
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn both_bundle_formats_carry_the_standard_library() -> io::Result<()> {
    let install = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let runner = project
        .path()
        .join(format!("fino{}", std::env::consts::EXE_SUFFIX));
    relocation::copy_runner(&runner)?;
    fs::write(project.path().join("main.luau"), SCRIPT)?;
    let build = |filename: &str, flags: &[&str]| -> io::Result<_> {
        let bin = project.path().join(filename);
        success(
            Command::new(&runner)
                .current_dir(project.path())
                .env("PATH", "")
                .arg("build")
                .args(flags)
                .args(["main.luau", "-o", filename])
                .output()?,
        );
        let relocated = install.path().join(filename);
        fs::rename(bin, &relocated)?;
        Ok(relocated)
    };
    let suffix = std::env::consts::EXE_SUFFIX;
    let source = build(&format!("read-source{suffix}"), &[])?;
    let bytecode = build(&format!("read-bytecode{suffix}"), &["--bytecode"])?;
    project.close()?;
    fs::write(install.path().join("notes.txt"), DATA)?;
    for app in [source, bytecode] {
        let output = Command::new(app)
            .current_dir(install.path())
            .env("PATH", "")
            .arg("notes.txt")
            .output()?;
        assert_eq!(lf(&success(output)), EXPECTED);
    }
    Ok(())
}
