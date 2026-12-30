use std::{fs, path::Path, process::Command};

use fino::{Entry, Namespaces, Repl, ReplInput, mlua};
use mlua::{Lua, Value};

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

const SCRIPT: &str = include_str!("../examples/runtime-compat/lune-fs.luau");
const GRANT: &str = "@lune/fs requires a filesystem grant";

fn entry(lua: &Lua, path: &Path) -> mlua::Result<mlua::Function> {
    let Entry::Script(chunk) = fino::load_entry(lua, path)? else {
        panic!("expected a script");
    };
    Ok(chunk)
}

#[test]
fn typed_import_is_bound_to_each_hosts_provider() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("compat.luau");
    fs::write(&script, SCRIPT)?;
    fn check(path: &Path) -> Result<(), String> {
        fino::check_file_with_namespaces(path, Namespaces::default().with_lune_fs())
    }
    assert!(fino::check_file(&script).unwrap_err().contains(GRANT));
    check(&script).unwrap();

    let lua = Lua::new();
    let ctx = lua.create_table()?;
    let args = lua.create_sequence_from(["virtual.txt", "virtual"])?;
    assert!(
        entry(&lua, &script)?
            .call::<()>((&ctx, &args))
            .unwrap_err()
            .to_string()
            .contains(GRANT)
    );

    let lua = Lua::new();
    let fs = fino::filesystem(&lua, |path| {
        assert_eq!(path, "virtual.txt");
        Ok(b"virtual text".to_vec())
    })?;
    // A read-only callback alone cannot grant directory listing.
    assert!(fino::install_lune_fs(&lua, &fs).is_err());
    fs.raw_set(
        "list",
        lua.create_function(|lua, path: String| {
            assert_eq!(path, "virtual");
            let listed = lua.create_table_from([("name", "virtual.txt"), ("kind", "file")])?;
            lua.create_sequence_from([listed])
        })?,
    )?;
    let other_vm = Lua::new();
    let error = fino::install_lune_fs(&other_vm, &fs).unwrap_err();
    assert!(error.to_string().contains("different Lua VM"), "{error}");
    fino::install_lune_fs(&lua, &fs)?;
    assert!(fino::install_lune_fs(&lua, &fs).is_err());
    let ctx = lua.create_table()?;
    let args = lua.create_sequence_from(["virtual.txt", "virtual"])?;
    let printed = lua.create_table()?;
    let captured = printed.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, text: String| captured.push(text))?,
    )?;
    entry(&lua, &script)?.call::<()>((&ctx, &args))?;
    assert_eq!(printed.raw_get::<String>(1)?, "virtual text:virtual.txt");

    let mut repl = Repl::new(&lua, &script, lua.create_table()?, Value::Nil, ctx, args)?;
    let ReplInput::Values(values) = repl.eval("require(\"@lune/fs\").readFile(\"virtual.txt\")")?
    else {
        panic!("expected REPL values");
    };
    assert_eq!(
        values[0].as_string().unwrap().as_bytes().as_ref(),
        b"virtual text"
    );

    fs::write(
        &script,
        SCRIPT.replace("fs.readFile(args[1])", "fs.readFile(42)"),
    )?;
    let rejected = check(&script).unwrap_err();
    assert!(rejected.contains("compat.luau:7:"), "{rejected}");
    assert!(
        rejected.contains("TypeError") && rejected.contains("fs.readFile(42)"),
        "{rejected}"
    );
    Ok(())
}

#[test]
fn bundled_namespace_requires_the_target_vm_grant() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("compat.luau");
    fs::write(&script, SCRIPT)?;
    assert!(
        fino::bundle::build(&script, false)
            .err()
            .unwrap()
            .contains(GRANT)
    );
    for bytecode in [false, true] {
        let built = fino::bundle::build_with_namespaces(
            &script,
            bytecode,
            Namespaces::default().with_lune_fs(),
        )
        .unwrap();
        let lua = Lua::new();
        // SAFETY: this runner just built the payload.
        let error = unsafe { fino::bundle::load_entry(&lua, &built.payload) }
            .err()
            .unwrap();
        assert!(error.to_string().contains(GRANT), "{error}");
    }
    Ok(())
}

#[test]
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    target_os = "linux",
    windows
))]
fn cli_and_relocated_bundles_use_the_same_names() -> Result<(), Box<dyn std::error::Error>> {
    let scripts = tempfile::tempdir()?;
    let data = tempfile::tempdir()?;
    let script = scripts.path().join("compat.luau");
    fs::write(&script, SCRIPT)?;
    let path = data.path().join("fixture.txt");
    fs::write(&path, "disk text")?;
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).arg("check").arg(&script).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let direct = Command::new(cli)
        .arg(&script)
        .arg(&path)
        .arg(data.path())
        .output()?;
    assert!(direct.status.success(), "{direct:?}");
    assert_eq!(lf(&direct.stdout), b"disk text:fixture.txt\n");

    let installed = tempfile::tempdir()?;
    let mut runners = Vec::new();
    for (kind, flag) in [("source", None), ("bytecode", Some("--bytecode"))] {
        let app = installed
            .path()
            .join(format!("{kind}{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(cli)
            .arg("build")
            .args(flag)
            .arg(&script)
            .arg("-o")
            .arg(&app)
            .output()?;
        assert!(built.status.success(), "{built:?}");
        runners.push(app);
    }
    scripts.close()?;
    for app in runners {
        let bundled = Command::new(app)
            .current_dir(installed.path())
            .arg(&path)
            .arg(data.path())
            .output()?;
        assert_eq!(bundled.status, direct.status, "{bundled:?}");
        assert_eq!(bundled.stdout, direct.stdout);
        assert_eq!(bundled.stderr, direct.stderr);
    }
    Ok(())
}
