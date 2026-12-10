use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const PAYLOAD: &[u8] = b"payload\0\xff\n";

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-move-file.luau")
}

fn run_example(lua: &Lua, provider: Table, root: &str) -> mlua::Result<String> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from([root])?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the file move script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_embedded_host_move_files_with_explicit_overwrite() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let lua = Lua::new();
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for path in ["src-fresh", "src-existing", "src-overwrite", "src-self"] {
            fs::write(root.join(path), PAYLOAD)?;
        }
        fs::write(root.join("dest-existing"), b"default")?;
        fs::write(root.join("dest-overwrite"), b"overwrite")?;
        let expected = "ok error ok ok ok error";
        if cli {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .arg(example())
                .arg(root)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        } else {
            assert_eq!(
                run_example(&lua, fino::disk_filesystem(&lua)?, root.to_str().unwrap())?,
                expected
            );
        }
        for path in ["src-fresh", "src-overwrite", "dest-missing"] {
            assert!(!root.join(path).exists(), "{path}");
        }
        for path in ["dest-fresh", "dest-overwrite", "src-existing", "src-self"] {
            assert_eq!(fs::read(root.join(path))?, PAYLOAD, "{path}");
        }
        assert_eq!(fs::read(root.join("dest-existing"))?, b"default");
    }
    Ok(())
}

#[test]
fn virtual_provider_receives_paths_and_optional_overwrite() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let provider = lua.create_table_from([(
        "move_file",
        lua.create_function(
            move |_, (source, dest, opts): (String, String, Option<Table>)| {
                let overwrite = opts
                    .map(|table| table.raw_get::<bool>("overwrite"))
                    .transpose()?;
                recorded.borrow_mut().push((source, dest, overwrite));
                Ok(())
            },
        )?,
    )])?;
    assert_eq!(run_example(&lua, provider, "virtual")?, "ok ok ok ok ok ok");
    let calls = calls.borrow();
    assert_eq!(
        calls
            .iter()
            .map(|(source, dest, flag)| (source.as_str(), dest.as_str(), *flag))
            .collect::<Vec<_>>(),
        [
            ("virtual/src-fresh", "virtual/dest-fresh", None),
            ("virtual/src-existing", "virtual/dest-existing", None),
            (
                "virtual/src-overwrite",
                "virtual/dest-overwrite",
                Some(true)
            ),
            ("virtual/src-self", "virtual/src-self", Some(true)),
            ("virtual/src-self", "virtual/src-self", None),
            ("virtual/missing", "virtual/dest-missing", Some(false)),
        ]
    );
    Ok(())
}

#[test]
fn rejects_invalid_options_and_non_file_sources() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let invalid = temp.path().join("invalid.luau");
    fs::write(
        &invalid,
        r#"--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)
fs.move_file(ctx, "source", "destination", {overwrite = 1})
"#,
    )?;
    let error = fino::check_file(&invalid).unwrap_err();
    assert!(
        error.contains("number") && error.contains("boolean"),
        "{error}"
    );

    let lua = Lua::new();
    let move_file: Function = fino::disk_filesystem(&lua)?.raw_get("move_file")?;
    let source = temp.path().join("source");
    fs::write(&source, PAYLOAD)?;
    let source_path = source.to_str().unwrap();
    let destination = temp.path().join("destination");
    let dest_path = destination.to_str().unwrap();
    let invalid = lua.create_table_from([("overwrite", 1)])?;
    let error = move_file
        .call::<()>((source_path, dest_path, invalid))
        .unwrap_err();
    assert!(error.to_string().contains("boolean overwrite"), "{error}");
    for path in [format!("{dest_path}/"), format!("{dest_path}\0ignored")] {
        let error = move_file.call::<()>((source_path, path)).unwrap_err();
        assert!(
            error.to_string().contains("expected a named entry"),
            "{error}"
        );
    }
    let directory = temp.path().join("directory");
    fs::create_dir(&directory)?;
    let error = move_file
        .call::<()>((directory.to_str().unwrap(), dest_path))
        .unwrap_err();
    assert!(
        error.to_string().contains("regular file or symlink"),
        "{error}"
    );
    assert!(!destination.exists());
    assert!(directory.is_dir());
    assert_eq!(fs::read(source)?, PAYLOAD);
    Ok(())
}

#[cfg(unix)]
#[test]
fn overwrite_moves_the_symlink_entry_and_keeps_both_targets() -> mlua::Result<()> {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source_link = root.join("source-link");
    let dest_link = root.join("dest-link");
    fs::write(root.join("source-target"), b"source")?;
    fs::write(root.join("dest-target"), b"destination")?;
    symlink("source-target", &source_link)?;
    symlink("dest-target", &dest_link)?;

    let lua = Lua::new();
    let move_file: Function = fino::disk_filesystem(&lua)?.raw_get("move_file")?;
    let options = lua.create_table_from([("overwrite", true)])?;
    move_file.call::<()>((
        source_link.to_str().unwrap(),
        dest_link.to_str().unwrap(),
        options,
    ))?;
    assert_eq!(
        source_link.symlink_metadata().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(fs::read_link(dest_link)?, PathBuf::from("source-target"));
    assert_eq!(fs::read(root.join("source-target"))?, b"source");
    assert_eq!(fs::read(root.join("dest-target"))?, b"destination");
    Ok(())
}

#[test]
fn concurrent_moves_without_overwrite_publish_exactly_one_source() -> mlua::Result<()> {
    use std::{sync::Barrier, thread};

    let temp = tempfile::tempdir()?;
    let destination = temp.path().join("destination");
    let sources = [temp.path().join("first"), temp.path().join("second")];
    for (index, source) in sources.iter().enumerate() {
        fs::write(source, [index as u8])?;
    }
    let ready = Barrier::new(sources.len());
    let results = thread::scope(|scope| {
        let threads = sources.each_ref().map(|source| {
            let (ready, destination) = (&ready, &destination);
            scope.spawn(move || {
                let lua = Lua::new();
                let move_file: Function = fino::disk_filesystem(&lua)
                    .unwrap()
                    .raw_get("move_file")
                    .unwrap();
                ready.wait();
                move_file
                    .call::<()>((source.to_str().unwrap(), destination.to_str().unwrap()))
                    .is_ok()
            })
        });
        threads.map(|thread| thread.join().unwrap())
    });
    assert_ne!(results[0], results[1]);
    for (index, source) in sources.iter().enumerate() {
        let path = if results[index] {
            assert!(!source.exists());
            &destination
        } else {
            source
        };
        assert_eq!(fs::read(path)?, [index as u8]);
    }
    Ok(())
}
