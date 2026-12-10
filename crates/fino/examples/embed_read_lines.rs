use std::{io, path::Path};

use fino::mlua::{Function, Lua, Table};

fn main() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/read-lines/main.luau");
    let module = fino::load_module(&lua, &script)?;

    let ctx = lua.create_table()?;
    ctx.raw_set(
        "fs",
        fino::filesystem(&lua, |path| match path {
            "notes.txt" => Ok(b"alpha\r\n\nbeta\n".to_vec()),
            _ => Err(io::ErrorKind::NotFound.into()),
        })?,
    )?;
    let read: Function = module.raw_get("read-input")?;
    let lines: Table = read.call((&ctx, "notes.txt"))?;
    let lines = lines
        .sequence_values::<String>()
        .collect::<Result<Vec<_>, _>>()?;
    println!("{}", lines.join("|"));
    Ok(())
}
