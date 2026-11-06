//! Lazy JSON adapter and unchanged pure-Lua Lunajson factories.
use mlua::{Function, Lua, Table};

pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let package: Table = lua.globals().get("package")?;
    let preload: Table = package.get("preload")?;
    for (name, source) in [
        (
            "fino._lunajson_decoder",
            include_str!("../vendor/lunajson/decoder.lua"),
        ),
        (
            "fino._lunajson_encoder",
            include_str!("../vendor/lunajson/encoder.lua"),
        ),
    ] {
        preload.raw_set(
            name,
            lua.create_function(move |lua, _: mlua::MultiValue| {
                lua.load(source).set_name(name).eval::<Function>()
            })?,
        )?;
    }
    preload.raw_set(
        "fino.json",
        lua.create_function(|lua, _: mlua::MultiValue| {
            let module: Table = lua
                .load(include_str!("../lua/fino/json.lua"))
                .set_name("@<fino-json>")
                .eval()?;
            let repl: Table = lua.globals().get("repl")?;
            let doc: Function = repl.get("doc")?;
            for (name, args, description) in [
                (
                    "encode",
                    vec!["value"],
                    "Encode a raw validated snapshot as compact JSON, without I/O or callbacks. Returns text, nil or nil, encode failure. Explicit null, dense arrays, string-keyed objects, UTF-8 and safe integral numbers; depth 128 and 16 MiB output limit. Object key order is unspecified.",
                ),
                (
                    "decode",
                    vec!["text"],
                    "Decode one complete UTF-8 JSON document. Returns value, nil or nil, decode failure; false and json.null remain values. Arrays/objects are ordinary tables; empty-array kind is tracked without metatables or public length fields. Integral numbers must be safe; 16 MiB input and depth 128 limits. No printing, file reads or host exit.",
                ),
                (
                    "array",
                    vec!["values?"],
                    "Return a shallow copied ordinary Lua array with preserved empty-array kind; no argument creates an empty array. Dense keys are validated without metamethods. Normal table insertion/removal works; use json.null for null elements. Nested values are checked by encode.",
                ),
                (
                    "object",
                    vec!["values?"],
                    "Return a shallow copied string-keyed JSON object; no argument creates an empty object. No mutation, conversion or callbacks; nested values are checked by encode.",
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
