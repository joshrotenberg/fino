//! Lazy pure-Lua CLI modules; parser construction belongs to the Lua adapter.
use mlua::{Function, Lua, Table};

pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let package: Table = lua.globals().get("package")?;
    let preload: Table = package.get("preload")?;
    preload.raw_set(
        "fino._argparse",
        lua.create_function(|lua, _: mlua::MultiValue| {
            // Upstream captures _G.arg at import. Keep its unused fallback
            // private, even if the host's real arg has an __index metamethod.
            let environment = lua.create_table()?;
            let fallback = lua.create_table()?;
            fallback.raw_set("__index", lua.globals())?;
            environment.set_metatable(Some(fallback))?;
            let private_globals = lua.create_table()?;
            private_globals.raw_set("arg", lua.create_table()?)?;
            environment.raw_set("_G", private_globals)?;
            lua.load(include_str!("../vendor/argparse/argparse.lua"))
                .set_name("@<fino-argparse>")
                .set_environment(environment)
                .eval::<Table>()
        })?,
    )?;
    preload.raw_set(
        "fino.cli",
        lua.create_function(|lua, _: mlua::MultiValue| {
            let module: Table = lua
                .load(include_str!("../lua/fino/cli.lua"))
                .set_name("@<fino-cli>")
                .eval()?;
            let repl: Table = lua.globals().get("repl")?;
            let doc: Function = repl.get("doc")?;
            for (name, args, description) in [
                (
                    "parse",
                    vec!["spec", "argv"],
                    "Parse explicit argv using raw validated declarations and snapshots. Returns result, nil or nil, argument failure. Result contains options and arguments; no printing or host exit. Malformed inputs raise; unexpected errors retain identity.",
                ),
                (
                    "help",
                    vec!["spec"],
                    "Return generated help from raw declarations without parsing argv, reading files or running actions. Help is an explicitly declared flag; no automatic output or host exit.",
                ),
            ] {
                let metadata = lua.create_table()?;
                metadata.raw_set("args", lua.create_sequence_from(args)?)?;
                metadata.raw_set("doc", description)?;
                doc.call::<Function>((module.raw_get::<Function>(name)?, metadata))?;
            }
            Ok(module)
        })?,
    )?;
    Ok(())
}
