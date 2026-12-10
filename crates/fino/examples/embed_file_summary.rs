use std::{env, path::Path};

use fino::mlua::{Function, Lua, Table};

fn main() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-summary/main.luau");
    let exports = fino::load_module(&lua, &script)?;
    let main: Function = exports.raw_get("main")?;

    let ctx = lua.create_table()?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    ctx.raw_set("io", fino::standard_output(&lua)?)?;
    let argv = lua.create_sequence_from(
        env::args_os()
            .skip(1)
            .map(|arg| lua.create_string(arg.as_encoded_bytes()))
            .collect::<fino::mlua::Result<Vec<_>>>()?,
    )?;
    let _workspace: Table = main.call((ctx, argv))?;
    Ok(())
}
