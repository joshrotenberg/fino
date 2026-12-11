#![cfg(feature = "lua-conversion")]

use std::collections::BTreeMap;

use fino::{
    bundle::{SourceBundle, pack_lua_graph},
    lua_conversion::{Dialect, GraphSource, convert_graph},
    mlua::{Function, Lua},
};

#[test]
fn a_pre_resolved_graph_packs_deterministically_and_keeps_module_locations() {
    let imports = BTreeMap::from([("./values", "app/values.lua"), ("alias", "app/values.lua")]);
    let no_imports = BTreeMap::new();
    let graph = || {
        convert_graph("app/main.lua", |path| match path {
            "app/main.lua" => Some(GraphSource {
                source: "local values = require('./values')\n\
                    assert(rawequal(values, require('alias')))\n\
                    values.unavailable = function() return require('./outside') end\n\
                    return values",
                dialect: Dialect::Lua51,
                imports: &imports,
            }),
            "app/values.lua" => Some(GraphSource {
                source: "local amount <const> = 42\n\
                    return {total = amount, fail = function()\n\
                    error('graph sentinel')\nend}",
                dialect: Dialect::Lua54,
                imports: &no_imports,
            }),
            _ => None,
        })
        .unwrap()
    };
    let first = graph();
    let second = graph();
    let payload = pack_lua_graph(&first).unwrap();
    assert_eq!(payload, pack_lua_graph(&second).unwrap());
    for (first, second) in first.modules().iter().zip(second.modules()) {
        assert_eq!(
            serde_json::to_value(&first.converted.source_map).unwrap(),
            serde_json::to_value(&second.converted.source_map).unwrap(),
        );
    }
    assert_eq!(
        first.modules()[1].converted.source_map.path,
        "app/values.lua"
    );
    assert_eq!(first.modules()[1].converted.source_map.generated_end, 4);

    let bundle = SourceBundle::parse(&payload).unwrap();
    assert_eq!(
        bundle.module_names().collect::<Vec<_>>(),
        ["app/main.lua", "app/values.lua"],
    );
    let lua = Lua::new();
    let loaded = bundle.load_module(&lua).unwrap();
    assert_eq!(loaded.exports.get::<i64>("total").unwrap(), 42);
    let fail: Function = loaded.exports.get("fail").unwrap();
    let error = fail.call::<()>(()).unwrap_err().to_string();
    assert!(
        error.contains("app/values.lua:3: graph sentinel"),
        "{error}"
    );

    let unavailable: Function = loaded.exports.get("unavailable").unwrap();
    let error = unavailable.call::<()>(()).unwrap_err().to_string();
    assert!(error.contains("app/main.lua:3:"), "{error}");
    assert!(
        error.contains("module not bundled for this importer: ./outside"),
        "{error}"
    );
}
