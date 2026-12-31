use std::{fs, path::Path};

use fino::mlua::{self, Function, Lua, LuaString, Table};

const LIST: &str = r#"
local fs = require("@fino/fs")
return { run = function(ctx: any, path: string): string
    local names = {}
    for _, entry in fs.list(ctx, path) do
        table.insert(names, entry.name .. ":" .. entry.kind)
    end
    return table.concat(names, " ")
end }
"#;

const READ: &str = r#"
local fs = require("@fino/fs")
return { run = function(ctx: any, path: string): string
    return fs.read(ctx, path)
end }
"#;

fn context(lua: &Lua, provider: Table) -> mlua::Result<Table> {
    lua.create_table_from([("fs", provider)])
}

fn function(lua: &Lua, dir: &Path, source: &str) -> mlua::Result<Function> {
    let entry = dir.join("entry.luau");
    fs::write(&entry, source)?;
    fino::load_module(lua, &entry)?.raw_get("run")
}

#[test]
fn list_is_sorted_by_name_from_the_disk_and_from_a_host() -> mlua::Result<()> {
    let lua = Lua::new();
    let scripts = tempfile::tempdir()?;
    let list = function(&lua, scripts.path(), LIST)?;
    let dir = tempfile::tempdir()?;
    for name in ["b", "a10", "a9", "é", "Z", "a"] {
        fs::write(dir.path().join(name), "")?;
    }
    fs::create_dir(dir.path().join("c"))?;
    let expected = "Z:file a:file a10:file a9:file b:file c:directory é:file";
    let path = dir.path().to_str().unwrap();
    let disk = context(&lua, fino::disk_filesystem(&lua)?)?;
    let listed: String = list.call((disk, path))?;
    assert_eq!(listed, expected);

    // A host's provider may give any order, and its table stays as it was.
    let provider: Table = lua
        .load(
            r#"
            local entries = table.freeze({
                { name = "b", kind = "file" }, { name = "c", kind = "directory" }, { name = "a", kind = "file" },
            })
            return { list = function() return entries end }
            "#,
        )
        .eval()?;
    let host = context(&lua, provider)?;
    let listed: String = list.call((host, "any"))?;
    assert_eq!(listed, "a:file b:file c:directory");
    Ok(())
}

#[test]
fn read_returns_the_bytes_of_files_of_any_size_and_names_the_path_in_errors() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = context(&lua, fino::disk_filesystem(&lua)?)?;
    let dir = tempfile::tempdir()?;
    let read_file = function(&lua, dir.path(), READ)?;
    let path = dir.path().join("file");
    // Around the size from which a file is read into the string itself, and
    // around the size of one piece of such a read.
    for size in [
        0, 1, 65_536, 1_048_575, 1_048_576, 1_048_577, 1_310_720, 1_310_721, 3_000_001,
    ] {
        let bytes: Vec<u8> = (0..size).map(|index: u32| (index % 253) as u8).collect();
        fs::write(&path, &bytes)?;
        let read: LuaString = read_file.call((&ctx, path.to_str().unwrap()))?;
        assert!(read.as_bytes() == bytes, "{size} bytes differ");
    }
    // The system reports a size of 0 for this one.
    #[cfg(target_os = "linux")]
    {
        let read: String = read_file.call((&ctx, "/proc/self/status"))?;
        assert!(read.starts_with("Name:"), "{read}");
    }
    for path in [dir.path().to_path_buf(), dir.path().join("missing")] {
        let path = path.to_str().unwrap();
        let error = read_file.call::<LuaString>((&ctx, path)).unwrap_err();
        assert!(
            error.to_string().contains(&format!("fs.read {path:?}")),
            "{error}"
        );
    }
    Ok(())
}
