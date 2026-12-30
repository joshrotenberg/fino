//! The Rust samples of `docs/runtime-namespaces.md`, compiled and run.
use std::{error::Error, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn filesystem(path: &Path) -> Result<()> {
    use fino::{Namespaces, mlua::Lua};

    let lua = Lua::new();
    let provider = fino::disk_filesystem(&lua)?;
    fino::install_lune_fs(&lua, &provider)?;
    let namespaces = Namespaces::default().with_lune_fs();
    fino::check_file_with_namespaces(path, namespaces)?;
    let entry = fino::load_entry(&lua, path)?;

    assert!(matches!(entry, fino::Entry::Script(_)));
    Ok(())
}

fn process(path: &Path) -> Result<()> {
    let lua = fino::mlua::Lua::new();
    let interrupt = fino::InterruptHandle::default();

    let ctx = fino::standard_context(&lua, interrupt)?;
    let provider = ctx.raw_get::<fino::mlua::Table>("process")?;
    fino::install_lune_process(&lua, &provider)?;
    let namespaces = fino::Namespaces::default().with_lune_process();

    fino::check_file_with_namespaces(path, namespaces)?;
    fino::load_entry(&lua, path)?;
    Ok(())
}

#[test]
fn namespace_samples_grant_their_modules() {
    let dir = tempfile::tempdir().unwrap();
    for (name, grant) in [
        ("fs", filesystem as fn(&Path) -> Result<()>),
        ("process", process),
    ] {
        let path = dir.path().join(format!("{name}.luau"));
        let source = format!("-- fino: script\nlocal m = require(\"@lune/{name}\")\nprint(m)\n");
        fs::write(&path, source).unwrap();
        grant(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
