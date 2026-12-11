use std::{env, path::PathBuf};

use fino::{
    load_module,
    mlua::{Function, Lua},
    standard_context,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let entry = PathBuf::from(args.next().ok_or("expected the staged Luau entry")?);
    fino::check_file(&entry)?;
    let lua = Lua::new();
    let context = standard_context(&lua, Default::default())?;
    let arguments = lua.create_sequence_from(args)?;
    let module = load_module(&lua, &entry)?;
    module
        .raw_get::<Function>("main")?
        .call::<()>((context, arguments))?;
    Ok(())
}
