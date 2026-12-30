use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const MARKED: &str = "\n  -- fino: lua54\nlocal amount <const> = 42\n\
    local function fail()\n    error('legacy sentinel')\nend\n\
    local function dormant() return math.abs('legacy-only') end\n\
    return {amount = amount, fail = fail, dormant = dormant}\n";

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn ordinary_compatible_lua_remains_available_without_a_marker() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(root.join("ordinary.lua"), "return {amount = 42}").unwrap();
    let output = run(root, &["-e", "return require('./ordinary').amount"]);
    assert_success(&output);
    assert_eq!(output.stdout, b"42\n");
}

#[cfg(not(feature = "lua-conversion"))]
#[test]
fn each_conversion_route_explains_how_to_enable_it() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(root.join("legacy.lua"), MARKED).unwrap();
    for args in [
        &["convert", "--from", "lua54", "legacy.lua"][..],
        &["-e", "return require('./legacy').amount"][..],
        &["check", "legacy.lua"][..],
    ] {
        let output = run(root, args);
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("build with --features lua-conversion"),
            "{error}"
        );
    }
}

#[test]
fn a_shebang_does_not_change_the_explicit_opt_in() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("legacy.lua"),
        "#!/usr/bin/env lua\r\n-- fino: lua54\r\nlocal value <const> = 42\r\nreturn value",
    )
    .unwrap();
    let output = run(root, &["-e", "return require('./legacy.lua')"]);
    if cfg!(feature = "lua-conversion") {
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");
    } else {
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("build with --features lua-conversion"),
            "{error}"
        );
    }
}

#[cfg(feature = "lua-conversion")]
mod enabled {
    use super::*;
    use fino::{lua_conversion, mlua::Lua};
    use serde_json::{Value, json};

    const ENTRY: &str = "--!strict\n-- fino: script\n\
        local legacy = require('./legacy.lua')\n\
        print(legacy.amount)\nreturn legacy.amount\n";

    #[test]
    fn standalone_conversion_matches_the_vm_free_api_and_emits_runnable_luau() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let source = MARKED.trim_start_matches("\n  -- fino: lua54\n");
        fs::write(root.join("legacy.lua"), source).unwrap();
        let expected =
            lua_conversion::convert_module("legacy.lua", source, lua_conversion::Dialect::Lua54)
                .unwrap();
        let plain = run(root, &["convert", "--from", "lua54", "legacy.lua"]);
        assert_success(&plain);
        assert_eq!(plain.stdout, expected.luau.as_bytes());
        let json = run(
            root,
            &["convert", "--json", "--from", "lua54", "legacy.lua"],
        );
        assert_success(&json);
        assert_eq!(
            serde_json::from_slice::<Value>(&json.stdout).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        // Exercise the already emitted source rather than the on-load converter.
        fs::write(root.join("already-converted.luau"), plain.stdout).unwrap();
        let output = run(
            root,
            &["-e", "return require('./already-converted').amount"],
        );
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");
        let unmarked = run(root, &["-e", "return require('./legacy').amount"]);
        assert!(!unmarked.status.success(), "{unmarked:?}");

        fs::write(root.join("unsupported.lua"), "local resource <close> = nil").unwrap();
        let diagnostic = run(root, &["convert", "--from", "lua54", "unsupported.lua"]);
        assert!(!diagnostic.status.success(), "{diagnostic:?}");
        let error = String::from_utf8_lossy(&diagnostic.stderr);
        assert!(
            error.contains("unsupported.lua:1:17: unsupported"),
            "{error}"
        );
    }

    #[test]
    fn conversion_reports_bare_cr_instead_of_silently_skipping_the_lua_source() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua54\rlocal x <const> = 1\rerror('example')\r",
        )
        .unwrap();
        for args in [
            &["convert", "--from", "lua54", "legacy.lua"][..],
            &["-e", "return require('./legacy')"][..],
            &["check", "legacy.lua"][..],
        ] {
            let output = run(root, args);
            assert!(!output.status.success(), "{output:?}");
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains("legacy.lua:1:15: bare CR line endings"),
                "{error}"
            );
        }
    }

    #[test]
    fn library_fill_ins_run_and_library_writes_are_reported_at_their_source() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        // Luau already has these members, so no statement assigns anything,
        // in a block or a function body either.
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua51\n\
             local count = table.getn\n\
             table.unpack = table.unpack or unpack\n\
             ;(count)({})\n\
             table.getn = (table.getn or count)\n\
             do table.sort = table.sort end\n\
             local function patch() os.time = os.time or error('no clock') end\n\
             patch()\n\
             return {amount = table.getn({table.unpack({4, 5, 6})})}\n",
        )
        .unwrap();
        fs::write(root.join("main.luau"), ENTRY).unwrap();
        assert_success(&run(root, &["check", "main.luau"]));
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"3\n");
        let converted = run(root, &["convert", "--from", "lua51", "legacy.lua"]);
        assert_success(&converted);
        fs::write(root.join("converted.luau"), converted.stdout).unwrap();
        let output = run(root, &["-e", "return require('./converted').amount"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"3\n");

        // Another module may have put a table of its own under the library's
        // name by the time this one loads. The fill-in then supplies what
        // that table lacks, in a source run and in both kinds of built app.
        fs::write(
            root.join("own.luau"),
            "_G.table = {getn = function() return 7 end}\n\
             print(require('./legacy.lua').amount)\n",
        )
        .unwrap();
        let output = run(root, &["own.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"7\n");
        for (app, build) in [
            ("app", &["build", "own.luau", "-o", "app"][..]),
            (
                "app-bytecode",
                &["build", "--bytecode", "own.luau", "-o", "app-bytecode"],
            ),
        ] {
            assert_success(&run(root, build));
            let output = Command::new(root.join(app)).output().unwrap();
            assert_success(&output);
            assert_eq!(output.stdout, b"7\n");
        }

        // A new or replaced member cannot work. Every route says where it is.
        for (statement, message) in [
            (
                "function string.starts(s, p) return s:sub(1, #p) == p end",
                "legacy.lua:3:10: adding string.starts to a builtin library is unsupported",
            ),
            (
                "string.trim2 = function(s) return s end",
                "legacy.lua:3:1: adding string.trim2 to a builtin library is unsupported",
            ),
            (
                "table.insert = function() end",
                "legacy.lua:3:1: assigning to the builtin table.insert is unsupported",
            ),
        ] {
            fs::write(
                root.join("legacy.lua"),
                format!(
                    "-- fino: lua51\nlocal amount = 42\n{statement}\nreturn {{amount = amount}}\n"
                ),
            )
            .unwrap();
            for args in [
                &["convert", "--from", "lua51", "legacy.lua"][..],
                &["main.luau"][..],
                &["check", "main.luau"][..],
            ] {
                let output = run(root, args);
                assert!(!output.status.success(), "{args:?}: {output:?}");
                let error = String::from_utf8_lossy(&output.stderr);
                assert!(error.contains(message), "{args:?}: {error}");
                assert!(error.contains("Fino's builtins are read-only"), "{error}");
            }
        }

        // A module that gives a library's name its own table may write to that.
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua51\n\
             table = {}\n\
             table.unpack = table.unpack or unpack\n\
             string = setmetatable({}, {__index = string})\n\
             function string.starts(s, p) return s:sub(1, #p) == p end\n\
             local found = string.starts('abc', 'ab') and table.unpack({42})\n\
             return {amount = found}\n",
        )
        .unwrap();
        assert_success(&run(root, &["check", "main.luau"]));
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");

        // Assigning a parameter of a library's name, or `X = X or …`, leaves
        // the library alone, and the fill-ins after them assign nothing.
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua51\n\
             local function merge(table, other) table = table or {} return table end\n\
             table.unpack = table.unpack or unpack\n\
             utf8 = utf8 or {}\n\
             utf8.char = utf8.char or error\n\
             return {amount = #merge(nil) + table.unpack({42})}\n",
        )
        .unwrap();
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");

        // A module that reaches its environment may have rebound the name, so
        // the statement stays and runs as it would in plain Luau.
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua51\n\
             local env = getfenv()\n\
             env.table = {}\n\
             table.unpack = table.unpack or unpack\n\
             return {amount = table.unpack({42})}\n",
        )
        .unwrap();
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");

        // A write that only runs later converts, and fails at its line when it runs.
        fs::write(
            root.join("legacy.lua"),
            "-- fino: lua51\n\
             local function install()\n\
             \x20   string.starts = function() end\n\
             end\n\
             return {amount = 42, install = install}\n",
        )
        .unwrap();
        assert_success(&run(root, &["main.luau"]));
        let output = run(root, &["-e", "require('./legacy.lua').install()"]);
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("legacy.lua:3: attempt to modify a readonly table"),
            "{error}"
        );
        assert!(
            error.contains("hint: if the table is a builtin library"),
            "{error}"
        );
    }

    #[test]
    fn fill_ins_run_as_in_lua_whether_or_not_they_are_guarded() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(
            root.join("legacy.lua"),
            r#"-- fino: lua51
local seen = {}
local function note(value) seen[#seen + 1] = tostring(value) end
-- Guarded: the libraries are Luau's own, so nothing is assigned.
table.unpack = table.unpack or unpack
os.time = (os.time or select)
string.len = string.len or error("no len")
math.pow = math.pow
do table.sort = table.sort or require("./missing_sort.lua") end
local function patch() utf8.char = utf8.char or 1; return true end
note(patch() and #{table.unpack({1, 2, 3})})
-- Left alone: these names are locals, and their tables have metatables.
local Proto = {magnitude = 5}
Proto.__index = Proto
local function cache(vector) vector.magnitude = vector.magnitude or 1 end
local value = setmetatable({}, Proto)
cache(value)
note(rawget(value, "magnitude"))
local writes = 0
local string = setmetatable({}, {
    __index = function() return 7 end,
    __newindex = function() writes = writes + 1 end,
})
string.len = string.len or 0
note(writes)
local function fill(os) for index = 1, 3 do os.time = os.time or index end return os.time end
note(fill({}))
local math = {}
math.min = math.min or
  6
math.max = math.max or ({7})[1]
note(math.min + math.max)
return {amount = table.concat(seen, " ")}
"#,
        )
        .unwrap();
        fs::write(root.join("main.luau"), ENTRY).unwrap();
        fs::write(root.join("missing_sort.lua"), "error('not loaded')").unwrap();
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"3 5 1 1 13\n");

        // A fill-in in another form is not guarded. Against Luau's own
        // library it fails where it runs, as any write to a library does.
        for statement in [
            "table.unpack = table.unpack or compat[\"unpack\"]",
            "table.unpack = table.unpack or unpack or error()",
            "table.unpack = table.unpack\n    or unpack",
            "math[\"pow\"] = math[\"pow\"]",
            "local table = table\ntable.unpack = table.unpack or unpack",
        ] {
            fs::write(
                root.join("legacy.lua"),
                format!(
                    "-- fino: lua51\nlocal compat = {{}}\n{statement}\nreturn {{amount = 1}}\n"
                ),
            )
            .unwrap();
            let converted = run(root, &["convert", "--from", "lua51", "legacy.lua"]);
            assert_success(&converted);
            assert!(
                String::from_utf8_lossy(&converted.stdout).contains(statement),
                "{statement}"
            );
            let output = run(root, &["main.luau"]);
            assert!(!output.status.success(), "{statement}: {output:?}");
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains("attempt to modify a readonly table")
                    && error.contains("hint: if the table is a builtin library"),
                "{statement}: {error}"
            );
        }
    }

    #[test]
    fn positions_after_a_guarded_fill_in_are_those_of_the_lua_source() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let lines = [
            "-- fino: lua51",
            "table.unpack = table.unpack or undefined_fallback(missing_name); local same = 1",
            "local unused = 1",
            "do os.time = os.time end",
            "local other = 2",
            "return {}",
        ];
        fs::write(root.join("legacy.lua"), lines.join("\n") + "\n").unwrap();
        // Inside a guarded statement, after it on its line, after one guard
        // and after two.
        let found = [
            (2, "undefined_fallback", "UnknownGlobal"),
            (2, "missing_name", "UnknownGlobal"),
            (2, "same", "LocalUnused"),
            (3, "unused", "LocalUnused"),
            (5, "other", "LocalUnused"),
        ]
        .map(|(line, name, code)| (line, lines[line - 1].find(name).unwrap() + 1, name, code));
        let output = run(root, &["check", "legacy.lua"]);
        assert_success(&output);
        let shown = String::from_utf8_lossy(&output.stderr);
        for (line, column, name, code) in found {
            let message = if code == "LocalUnused" {
                format!("Variable '{name}' is never used; prefix with '_' to silence")
            } else {
                format!("Unknown global '{name}'; consider assigning to it first")
            };
            let expected = format!(
                "legacy.lua:{line}:{column}: {code}: {message}\n{}\n{}^\n",
                lines[line - 1],
                " ".repeat(column - 1)
            );
            assert!(shown.contains(&expected), "{expected}\n{shown}");
        }
        // A guard is on one line, so it adds no lint of its own.
        assert_eq!(shown.matches("legacy.lua:").count(), found.len(), "{shown}");
        let output = run(root, &["check", "--json", "legacy.lua"]);
        assert_success(&output);
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let ranges: Vec<Value> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["range"].clone())
            .collect();
        let expected: Vec<Value> = found
            .iter()
            .map(|(line, column, name, _)| {
                json!({
                    "start": {"line": line, "column": column},
                    "end": {"line": line, "column": column + name.len()},
                })
            })
            .collect();
        assert_eq!(ranges, expected);

        // A fill-in on more than one line is not guarded, and is checked as written.
        fs::write(
            root.join("spread.lua"),
            "-- fino: lua51\ntable.unpack = table.unpack\n    or unpack\nlocal after = 1\n",
        )
        .unwrap();
        let output = run(root, &["check", "spread.lua"]);
        assert_success(&output);
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "spread.lua:4:7: LocalUnused: Variable 'after' is never used; \
             prefix with '_' to silence\nlocal after = 1\n      ^\n"
        );

        // An import that cannot be resolved is reported where the Lua names it.
        let mut lines = lines;
        lines[4] = "local helper = require(\"./missing\")";
        fs::write(root.join("legacy.lua"), lines.join("\n") + "\n").unwrap();
        fs::write(root.join("main.luau"), "return require('./legacy.lua')\n").unwrap();
        for args in [
            &["check", "main.luau"][..],
            &["build", "main.luau", "-o", "app"],
            &["build", "--bytecode", "main.luau", "-o", "app"],
        ] {
            let output = run(root, args);
            assert!(!output.status.success(), "{args:?}: {output:?}");
            let shown = String::from_utf8_lossy(&output.stderr);
            let expected = format!(
                "legacy.lua:5:24: module \"./missing\" not found\n{}\n{}^^^^^^^^^^^\n",
                lines[4],
                " ".repeat(23)
            );
            assert!(shown.contains(&expected), "{args:?}: {shown}");
        }
    }

    #[test]
    fn the_converter_knows_the_members_of_the_frozen_libraries() -> fino::mlua::Result<()> {
        let lua = Lua::new();
        fino::freeze_builtins(&lua)?;
        for (name, members) in lua_conversion::BUILTIN_LIBRARIES {
            let library: fino::mlua::Table = lua.globals().get(name)?;
            assert!(library.is_readonly(), "{name} is not frozen");
            let mut found = library
                .pairs::<String, fino::mlua::Value>()
                .map(|pair| pair.map(|(key, _)| key))
                .collect::<fino::mlua::Result<Vec<_>>>()?;
            found.sort();
            assert_eq!(found, members, "{name}");
        }
        Ok(())
    }

    #[test]
    fn mixed_graph_keeps_its_typed_caller_and_original_runtime_locations() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(root.join("legacy.lua"), MARKED).unwrap();
        fs::write(root.join("main.luau"), ENTRY).unwrap();

        let checked = run(root, &["check", "--json", "main.luau"]);
        assert_success(&checked);
        assert_eq!(
            serde_json::from_slice::<Value>(&checked.stdout).unwrap()["ok"],
            true
        );
        let output = run(root, &["main.luau"]);
        assert_success(&output);
        assert_eq!(output.stdout, b"42\n");

        let lua = Lua::new();
        let exports = fino::load_module(&lua, &root.join("legacy.lua")).unwrap();
        assert_eq!(exports.get::<u32>("amount").unwrap(), 42);

        fs::write(
            root.join("bad-type.luau"),
            ENTRY.replace(
                "print(legacy.amount)",
                "local wrong: string = legacy.amount",
            ),
        )
        .unwrap();
        let bad_type = run(root, &["check", "--json", "bad-type.luau"]);
        assert!(!bad_type.status.success(), "{bad_type:?}");
        let report = serde_json::from_slice::<Value>(&bad_type.stdout).unwrap();
        let errors: Vec<_> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["severity"] == "error")
            .collect();
        assert_eq!(errors.len(), 1, "{report}");
        let error = errors[0];
        assert_eq!(error["code"], "TypeError");
        assert_eq!(error["path"], "bad-type.luau");
        assert_eq!(error["range"]["start"], json!({"line":4,"column":23}));

        let error_source = ENTRY.replace("print(legacy.amount)", "legacy.fail()");
        fs::write(root.join("fail.luau"), &error_source).unwrap();
        let failure = run(root, &["fail.luau"]);
        assert!(!failure.status.success(), "{failure:?}");
        let error = String::from_utf8_lossy(&failure.stderr);
        assert!(error.contains("legacy.lua:5: legacy sentinel"), "{error}");
        assert!(error.contains("fail.luau:4:"), "{error}");
    }

    #[test]
    fn source_and_bytecode_bundles_run_without_the_original_lua_module() {
        use fino::bundle;

        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(root.join("legacy.lua"), MARKED).unwrap();
        let entry = root.join("main.luau");
        fs::write(&entry, ENTRY.replace("print(legacy.amount)\n", "")).unwrap();
        let source = bundle::build(&entry, false).unwrap();
        let bytecode = bundle::build(&entry, true).unwrap();
        fs::remove_file(root.join("legacy.lua")).unwrap();
        for built in [source, bytecode] {
            let lua = Lua::new();
            // The payload was built by Fino above, so its bytecode is trusted.
            let loaded = unsafe { bundle::load_entry(&lua, &built.payload) }.unwrap();
            let fino::Entry::Script(chunk) = loaded.entry else {
                panic!("expected a script");
            };
            assert_eq!(chunk.call::<u32>(()).unwrap(), 42);
        }
    }
}
