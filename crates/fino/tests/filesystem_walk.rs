use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table},
};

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

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fs-walk.luau")
}

fn tree(root: &Path) -> io::Result<()> {
    fs::create_dir_all(root.join("alpha/nested"))?;
    for file in ["z.txt", "alpha/a.txt", "alpha/nested/leaf.txt"] {
        fs::write(root.join(file), [])?;
    }
    Ok(())
}

#[test]
fn cli_and_rust_host_walk_the_same_tree_depth_first() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    tree(root)?;
    for (depth, expected) in [
        (
            None,
            "1 directory alpha\n2 file a.txt\n2 directory nested\n3 file leaf.txt\n1 file z.txt\n",
        ),
        (Some("1"), "1 directory alpha\n1 file z.txt\n"),
        (Some("0"), ""),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .arg(example())
            .arg(root)
            .args(depth)
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(lf(&output.stdout), expected.as_bytes());
    }

    let lua = Lua::new();
    let ctx = lua.create_table_from([
        ("fs", fino::disk_filesystem(&lua)?),
        ("path", fino::native_paths(&lua)?),
    ])?;
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let args = lua.create_sequence_from([root.to_str().unwrap()])?;
    let Entry::Script(script) = fino::load_entry(&lua, &example())? else {
        panic!("expected the filesystem walk script");
    };
    let result: Table = script.call((ctx, args))?;
    let result = result
        .sequence_values::<String>()
        .collect::<mlua::Result<Vec<_>>>()?;
    // Join one component at a time: the walk returns native separators.
    let expected = [
        &["alpha"][..],
        &["alpha", "a.txt"],
        &["alpha", "nested"],
        &["alpha", "nested", "leaf.txt"],
        &["z.txt"],
    ]
    .map(|parts| {
        let mut path = root.to_owned();
        path.extend(parts);
        path.to_str().unwrap().to_owned()
    });
    assert_eq!(result, expected);
    Ok(())
}

#[test]
fn walk_lists_virtual_directories_only_when_needed_and_can_retry_a_read() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    let fs = lua.create_table()?;
    let directory = Path::new("virtual")
        .join("nested")
        .to_str()
        .unwrap()
        .to_owned();
    let visits = Rc::new(RefCell::new(Vec::new()));
    let observed = visits.clone();
    let nested = directory.clone();
    fs.raw_set(
        "list",
        lua.create_function(move |lua, path: String| {
            let mut observed = observed.borrow_mut();
            observed.push(path.clone());
            if path == "virtual" {
                let file = lua.create_table_from([("name", "z.txt"), ("kind", "file")])?;
                let dir = lua.create_table_from([("name", "nested"), ("kind", "directory")])?;
                return lua.create_sequence_from([file, dir]);
            }

            assert_eq!(path, nested);
            if observed.len() == 2 {
                return Err(mlua::Error::runtime("provider read failed"));
            }
            let file = lua.create_table_from([("name", "child.txt"), ("kind", "file")])?;
            lua.create_sequence_from([file])
        })?,
    )?;
    ctx.raw_set("fs", fs)?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local fs = require("@fino/fs")
local ctx = ...
return fs.walk(ctx, "virtual")
"#,
    )?;
    let next: Function = script.call(ctx)?;
    assert!(visits.borrow().is_empty());

    let first: Table = next.call(())?;
    assert_eq!(first.raw_get::<String>("path")?, directory);
    assert_eq!(*visits.borrow(), ["virtual"]);
    assert!(
        next.call::<Table>(())
            .unwrap_err()
            .to_string()
            .contains("provider read failed")
    );
    let child: Table = next.call(())?;
    assert_eq!(child.raw_get::<String>("name")?, "child.txt");
    let sibling: Table = next.call(())?;
    assert_eq!(sibling.raw_get::<String>("name")?, "z.txt");
    assert!(next.call::<Option<Table>>(())?.is_none());
    assert!(next.call::<Option<Table>>(())?.is_none());
    assert_eq!(*visits.borrow(), ["virtual", &directory, &directory]);
    Ok(())
}

#[test]
fn disk_walk_checks_interrupts_without_a_vm_hook() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    fs::write(temp.path().join("file.txt"), [])?;
    let lua = Lua::new();
    let ctx = lua.create_table_from([
        ("fs", fino::disk_filesystem(&lua)?),
        ("path", fino::native_paths(&lua)?),
    ])?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local fs = require("@fino/fs")
local ctx, root = ...
return fs.walk(ctx, root)
"#,
    )?;
    let next: Function = script.call((ctx, temp.path().to_str().unwrap()))?;
    let interrupt = InterruptHandle::default();
    let result = interrupt.run(|| {
        assert!(interrupt.request());
        let error = next.call::<Table>(()).unwrap_err();
        assert!(
            error.to_string().contains("evaluation interrupted"),
            "{error}"
        );
        Err::<(), _>(error)
    });
    assert!(result.unwrap_err().downcast_ref::<Interrupted>().is_some());

    let entry: Table = interrupt.run(|| next.call(()))?;
    assert_eq!(entry.raw_get::<String>("name")?, "file.txt");
    assert!(next.call::<Option<Table>>(())?.is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn directory_links_are_reported_as_entries() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::create_dir(root.join("real"))?;
    std::os::unix::fs::symlink(root, root.join("real").join("loop"))?;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example())
        .arg(root)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1 directory real\n2 symlink loop\n");
    Ok(())
}
