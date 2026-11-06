//! Lazy portable TOML adapter; independent of static project TOML parsing.
use mlua::{Function, Lua, Table};

pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let package: Table = lua.globals().get("package")?;
    let preload: Table = package.get("preload")?;
    preload.raw_set(
        "fino._tinytoml",
        lua.create_function(|lua, _: mlua::MultiValue| {
            lua.load(include_str!("../vendor/tinytoml/compat/tinytoml.lua"))
                .set_name("@<fino-tinytoml>")
                .eval::<Table>()
        })?,
    )?;
    preload.raw_set(
        "fino.toml",
        lua.create_function(|lua, _: mlua::MultiValue| {
            let module: Table = lua
                .load(include_str!("../lua/fino/toml.lua"))
                .set_name("@<fino-toml>")
                .eval()?;
            let repl: Table = lua.globals().get("repl")?;
            let doc: Function = repl.get("doc")?;
            for (name, args, description) in [
                (
                    "decode",
                    vec!["text"],
                    "Decode one complete UTF-8 TOML document without I/O or callbacks. Returns object, nil or nil, decode failure with upstream line when available. Native mutable arrays/objects preserve empty kinds; explicit kind/text temporal values stay distinct from ordinary strings. Native int64/float semantics, depth 128 including root, 16 MiB input; unexpected errors and interruption propagate unchanged.",
                ),
                (
                    "encode",
                    vec!["value"],
                    "Encode a raw validated object snapshot as TOML without I/O or callbacks. Returns text, nil or nil, encode failure. Rejects cycles, unsupported values/metatables and sparse/mixed keys; revalidates temporal edits. Preserves int64, floats and empty kinds. Depth 128 including root; 16 MiB output checked after allocation. Key order is unspecified.",
                ),
                (
                    "array",
                    vec!["values?"],
                    "Return a shallow copied ordinary Lua array preserving empty-array kind without metatables/length fields. No argument or nil creates an empty array. Reject sparse/mixed keys and metatables without hooks; nested values are checked by encode. Returns one value or raises a usage error.",
                ),
                (
                    "object",
                    vec!["values?"],
                    "Return a shallow copied string-keyed TOML object; no argument or nil creates an empty object. Preserves child identities; nested values are checked by encode. No hooks or mutation. Returns one value or raises a usage error.",
                ),
                (
                    "temporal",
                    vec!["kind", "text"],
                    "Construct an editable plain kind/text temporal value using upstream date validation. Kinds: datetime, datetime-local, date-local, time-local. No clock/timezone conversion; fractions/offsets preserved, omitted seconds normalized. Ordinary date-looking strings remain strings. Encoding revalidates edits. Returns one value or raises a usage error.",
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
