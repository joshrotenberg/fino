use std::{env, error::Error, fs, path::Path};

use fino::{bundle::SourceBundle, mlua::Lua};

#[cfg(feature = "lua-conversion")]
fn emit(path: &Path) -> Result<(), Box<dyn Error>> {
    use std::{collections::BTreeMap, io};

    use fino::lua_conversion::{Dialect, GraphSource, convert_graph};

    let imports = BTreeMap::from([("./values", "app/values.lua")]);
    let no_imports = BTreeMap::new();
    let graph = convert_graph("app/main.lua", |path| match path {
        "app/main.lua" => Some(GraphSource {
            source: "return require('./values')",
            dialect: Dialect::Lua51,
            imports: &imports,
        }),
        "app/values.lua" => Some(GraphSource {
            source: "local amount <const> = 42\nreturn { total = amount }",
            dialect: Dialect::Lua54,
            imports: &no_imports,
        }),
        _ => None,
    })?;
    fs::write(path, fino::bundle::pack_lua_graph(&graph)?)?;
    let maps: Vec<_> = graph
        .modules()
        .iter()
        .map(|module| &module.converted.source_map)
        .collect();
    serde_json::to_writer_pretty(io::stdout().lock(), &maps)?;
    println!();
    Ok(())
}

#[cfg(not(feature = "lua-conversion"))]
fn emit(_: &Path) -> Result<(), Box<dyn Error>> {
    Err("building a graph requires --features lua-conversion".into())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [command, path] = args.as_slice() else {
        return Err("usage: lua_graph_bundle emit|run BUNDLE".into());
    };
    let path = Path::new(path);
    match command.to_str() {
        Some("emit") => emit(path),
        Some("run") => {
            let payload = fs::read(path)?;
            let source = SourceBundle::parse(&payload)?;
            let lua = Lua::new();
            let loaded = source.load_module(&lua)?;
            println!("{}", loaded.exports.get::<i64>("total")?);
            Ok(())
        }
        _ => Err("usage: lua_graph_bundle emit|run BUNDLE".into()),
    }
}
