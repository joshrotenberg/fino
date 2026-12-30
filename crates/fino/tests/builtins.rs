//! The `fino` command freezes Luau's builtin libraries so modules run on the
//! VM's fast paths. Assigning a library member raises an error where it used
//! to take effect. The global table stays an ordinary table, and script
//! globals, `print`, `require` and host globals stay live.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use fino::mlua::{self, Function, Lua, Table};

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. A `-e` run writes LF everywhere.
fn lf(stdout: &[u8]) -> String {
    let text = String::from_utf8_lossy(stdout);
    if cfg!(windows) {
        text.replace("\r\n", "\n")
    } else {
        text.into_owned()
    }
}

fn run(root: &Path, source: &str) -> Output {
    let entry = root.join("main.luau");
    fs::write(&entry, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&entry)
        .output()
        .unwrap()
}

#[test]
fn the_cli_rejects_assignments_to_library_members() {
    let temp = tempfile::tempdir().unwrap();
    for (source, message) in [
        (
            "math.floor = function() return 42 end\nprint(math.floor(1.5))",
            "attempt to modify a readonly table",
        ),
        (
            "function string.trim(text) return text end",
            "attempt to modify a readonly table",
        ),
        (
            "rawset(string, 'trim', function() end)",
            "attempt to modify a readonly table",
        ),
        (
            "_G.string.upper = function() return 'patched' end",
            "attempt to modify a readonly table",
        ),
        (
            "getmetatable('').__index = {upper = function() return 'patched' end}",
            "attempt to modify a readonly table",
        ),
        (
            "table.insert(rawget(_G, 'math'), 1)",
            "attempt to modify a readonly table",
        ),
    ] {
        let output = run(temp.path(), source);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{source}: {output:?}");
        assert!(stderr.contains(message), "{source}: {stderr}");
        assert!(stderr.contains("main.luau:1"), "{source}: {stderr}");
        // Luau does not name the table, so the command says how to extend a library.
        assert_eq!(
            stderr.contains("hint: if the table is a builtin library")
                && stderr.contains("local text = setmetatable({}, {__index = string})"),
            message == "attempt to modify a readonly table",
            "{source}: {stderr}"
        );
        assert!(output.stdout.is_empty(), "{source}: {output:?}");
    }
}

#[test]
fn the_cli_keeps_script_globals_print_and_each_modules_require_live() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("nested")).unwrap();
    fs::write(
        temp.path().join("nested/helper.luau"),
        r#"
local sibling = require("./sibling")
return {
    shared = function() return shared end,
    floor = function(n) return math.floor(n) end,
    announce = function(text) print(text) end,
    sibling = sibling,
}
"#,
    )
    .unwrap();
    fs::write(temp.path().join("nested/sibling.luau"), "return 'sibling'").unwrap();
    let output = run(
        temp.path(),
        r#"
local helper = require("./nested/helper")
local json = require("@fino/json")
counter = 1
counter += 1
_G.shared = "set through _G"
local builtin_print, lines = print, {}
_G.print = function(text) table.insert(lines, "wrapped " .. text) end
helper.announce("from the helper")
_G.print = builtin_print
-- A module may reuse a builtin's name for its own global.
math = {floor = function() return 42 end}
local total = 0
for index, value in ipairs({1.5, 2.5}) do
    total += helper.floor(value) * index
end
print(json.encode({
    counter, shared, helper.shared(), lines[1], math.floor(1.5), total,
    helper.sibling, type(rawget(_G, "shared")), _G.string == string,
}))
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        "[2,\"set through _G\",\"set through _G\",\"wrapped from the helper\",42,5,\"sibling\",\"string\",true]\n"
    );
}

#[test]
fn the_cli_keeps_the_global_table_an_ordinary_table() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(
        temp.path(),
        r#"
-- Libraries find out what the runtime has by asking the global table.
local bit = rawget(_G, "bit32") or rawget(_G, "bit")
print(bit == bit32, rawget(_G, "unpack") == unpack, rawget(_G, "utf8") == utf8,
    rawget(_G, "jit"), rawget(_G, "nope") == nil, rawequal(_G.math, math))

_G.shared = "set through _G"
rawset(_G, "raw", "set with rawset")
local seen, count = {}, 0
for name, value in pairs(_G) do seen[name] = value end
for _ in next, _G do count += 1 end
print(seen.string == string, seen.type == type, seen.print == print,
    seen.shared, seen.raw, rawget(_G, "shared"), count > 30, getmetatable(_G))

-- A script may guard the global table with a metatable of its own.
setmetatable(_G, {
    __index = function(_, name) error("undeclared global " .. name, 2) end,
})
local ok, message = pcall(function() return undeclared end)
print(ok, string.find(message, "undeclared global undeclared", 1, true) ~= nil,
    math.floor(1.5), shared, type(getmetatable(_G)))
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        "true\ttrue\ttrue\tnil\ttrue\ttrue\n\
         true\ttrue\ttrue\tset through _G\tset with rawset\tset through _G\ttrue\tnil\n\
         false\ttrue\t1\tset through _G\ttable\n"
    );
}

#[test]
fn a_builtin_name_replaced_in_the_global_table_reaches_run_time_lookups_and_later_modules() {
    let temp = tempfile::tempdir().unwrap();
    let helper = "return {\n\
        floor = function(n) return math.floor(n) end,\n\
        value = function(n) local floor, library = math.floor, math return floor(n), library end,\n\
        kind = function(value) local name = type return type(value), name(value) end,\n\
    }";
    for name in ["before", "after", "later"] {
        fs::write(temp.path().join(format!("{name}.luau")), helper).unwrap();
    }
    let output = run(
        temp.path(),
        r#"
local before = require("./before")
local builtin = math
_G.math = {floor = function() return 42 end}
local after = require("./after")
print(math.floor(1.5), _G.math.floor(1.5), rawget(_G, "math").floor(1.5),
    loadstring("return math.floor(1.5)")(), before.floor(1.5), after.floor(1.5))
-- The value a module reads for a builtin is the function its fast call runs.
local early, early_library = before.value(1.5)
local late, late_library = after.value(1.5)
print(early, early_library == builtin, math == builtin, late, late_library == _G.math)
rawset(_G, "type", function() return "patched" end)
local later = require("./later")
print(type(1), _G.type(1), later.floor(1.5))
print(before.kind(1))
-- These two loaded while a builtin's name was replaced, so they look every
-- builtin up as they run.
print(after.kind(1))
print(later.kind(1))
-- Fast calls in the modules compiled against the builtins never saw a replacement.
_G.math = builtin
print(before.floor(2.5), after.floor(2.5), later.floor(2.5))
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        "1\t42\t42\t42\t1\t42\n\
         1\ttrue\ttrue\t42\ttrue\n\
         number\tpatched\t42\n\
         number\tnumber\n\
         patched\tpatched\n\
         patched\tpatched\n\
         2\t2\t2\n"
    );
}

const SCENARIOS: &str = r#"
return function(): string
    local lines = {}
    local function record(name: string, ...: any)
        local values = table.pack(...)
        for index = 1, values.n do
            values[index] = tostring(values[index])
        end
        table.insert(lines, name .. ": " .. table.concat(values, " "))
    end

    -- Libraries find out what the runtime has by asking the global table.
    _G.marker = "set"
    local found = {}
    for name, value in pairs(_G) do
        found[name] = value
    end
    record("detected", rawget(_G, "bit32") == bit32, rawget(_G, "unpack") == unpack,
        rawget(_G, "nope") == nil, found.string == string, found.marker)

    -- A module required after a replacement sees it.
    local real_math = math
    _G.math = setmetatable({floor = function() return 42 end}, {__index = math})
    local late_math = require("./late_math")
    record("replaced before require", math.floor(1.5), late_math(1.5))
    _G.math = real_math
    record("put back", late_math(1.5))

    local real_string = string
    _G.string = setmetatable({trim = function() return "trimmed" end}, {__index = string})
    record("extended before require", require("./late_string")(" x "))
    _G.string = real_string

    -- A module required before a replacement keeps the builtin.
    local early_type = require("./early_type")
    local real_type = type
    _G.type = function() return "patched" end
    record("replaced after require", type(1), early_type(1), require("./late_type")(1))
    _G.type = real_type

    local real_os = os
    _G.os = nil
    record("removed before require", os == real_os, require("./late_os")())
    _G.os = real_os
    return table.concat(lines, "\n")
end
"#;

const SCENARIO_RESULTS: &str = "\
detected: true true true true set
replaced before require: 1 42 42
put back: 1 1
extended before require: trimmed A
replaced after require: number number number patched patched
removed before require: true true
";

#[test]
fn every_way_of_running_a_program_binds_a_modules_builtins_at_its_first_require() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let kind =
        "return function(value) local name = type return type(value) .. ' ' .. name(value) end";
    for (file, source) in [
        ("scenarios.luau", SCENARIOS),
        (
            "late_math.luau",
            "return function(n) local floor = math.floor return math.floor(n) .. ' ' .. floor(n) end",
        ),
        (
            "late_string.luau",
            "local s = string\nreturn function(text) return s.trim(text) .. ' ' .. string.upper('a') end",
        ),
        ("early_type.luau", kind),
        ("late_type.luau", kind),
        ("late_os.luau", "return function() return os == nil end"),
        ("main.luau", "print(require('./scenarios')())"),
        (
            "tests/scenarios.test.luau",
            "return {scenarios = function() print(require('../scenarios')()) end}",
        ),
        (
            "tool.luau",
            r#"
local scenarios = require("./scenarios")
return {
    tool = {
        name = "scenarios",
        description = "Run the scenarios.",
        input = {type = "object", additionalProperties = false},
        output = {type = "object", properties = {text = {type = "string"}}, required = {"text"}},
    },
    run = function() return {text = scenarios()} end,
}
"#,
        ),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let stdout = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let fino = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        stdout(command.current_dir(root).args(args).output().unwrap())
    };
    let mut routes = vec![
        ("fino FILE", fino(&["main.luau"])),
        ("fino -e", fino(&["-e", "print(require('./scenarios')())"])),
    ];
    for (route, build) in [
        ("fino build", &["build", "main.luau", "-o", "app"][..]),
        (
            "fino build --bytecode",
            &["build", "--bytecode", "main.luau", "-o", "app-bytecode"],
        ),
    ] {
        fino(build);
        let app = root.join(build[build.len() - 1]);
        routes.push((route, stdout(Command::new(app).output().unwrap())));
    }
    let tested = fino(&["test"]);
    let (printed, report) = tested.split_once("PASS ").unwrap();
    assert!(report.contains("1 passed, 0 failed"), "{tested}");
    routes.push(("fino test", printed.to_owned()));
    #[cfg(all(feature = "mcp", unix))]
    {
        fino(&["--mcp", "mcp", "publish", "tool.luau", "-o", "tool.finomcp"]);
        // The second call starts from the builtins again and finds every
        // module already loaded.
        let client = r#"
local mcp = require("@fino/mcp")
local ctx, argv = ...
return mcp.with_stdio(ctx, {
    command = argv[1],
    args = {"--mcp", "mcp", "serve", "--artifact", "tool.finomcp"},
}, function(client)
    local first = client.call_tool("scenarios", {}).structuredContent.text
    local second = client.call_tool("scenarios", {}).structuredContent.text
    return if first == second then first else first .. "\nthen\n" .. second
end)
"#;
        let server = env!("CARGO_BIN_EXE_fino");
        let called = fino(&["--mcp", "--lang", "luau", "-e", client, server]);
        routes.push(("MCP artifact", called));
    }
    for (route, output) in routes {
        let output = if route == "fino -e" {
            output
        } else {
            lf(output.as_bytes())
        };
        assert_eq!(output, SCENARIO_RESULTS, "{route}");
    }
}

#[test]
fn the_cli_leaves_each_library_a_plain_frozen_table_that_can_be_copied() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(
        temp.path(),
        r#"
local text = table.clone(string)
function text.trim(value) return (value:gsub("^%s+", "")) end
text.upper = function() return "copy" end
local numbers = table.clone(math)
numbers.half = 0.5
local total = 0
for index = 1, 3 do total += math.floor(index + numbers.half) end
print(
    getmetatable(string), getmetatable(math), getmetatable(text),
    table.isfrozen(string), table.isfrozen(math), table.isfrozen(text),
    text.trim("  x"), text.upper("a"), text.rep("ab", 2),
    string.upper("a"), ("x"):upper(), numbers.floor(2.5), total
)
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        "nil\tnil\tnil\ttrue\ttrue\tfalse\tx\tcopy\tabab\tA\tX\t2\t6\n"
    );
}

#[test]
fn the_table_the_hint_recommends_checks_in_strict_mode_and_runs() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(
        temp.path(),
        r#"--!strict
local text = setmetatable({}, {__index = string})
function text.trim(value: string): string
    return (value:gsub("^%s+", ""))
end
print(text.trim("  x") .. text.upper("a") .. text.rep("b", 2), getmetatable(string))
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), "xAbb\tnil\n");
    let check = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(temp.path().join("main.luau"))
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
    assert!(check.stderr.is_empty(), "{check:?}");
}

#[test]
fn the_cli_reuses_the_closure_of_a_function_literal_without_upvalues() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("helper.luau"),
        "return function() return function() return 1 end end",
    )
    .unwrap();
    let output = run(
        temp.path(),
        r#"
local make = require("./helper")
local function here() return function() return 2 end end
print(make() == make(), here() == here(), make()() + here()())
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), "true\ttrue\t3\n");
}

fn module(lua: &Lua, root: &Path, source: &str) -> mlua::Result<Table> {
    let entry = root.join("module.luau");
    fs::write(&entry, source)?;
    fino::load_module(lua, &entry)
}

#[test]
fn a_host_vm_keeps_dynamic_builtins_until_it_freezes_them() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let exports = module(
        &lua,
        temp.path(),
        "math.floor = function() return 42 end\nreturn {floor = function(n) return math.floor(n) end}",
    )?;
    assert_eq!(exports.get::<Function>("floor")?.call::<i64>(1.5)?, 42);
    Ok(())
}

#[test]
fn a_frozen_host_vm_reports_library_writes_and_keeps_its_global_table_live() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    lua.globals().set("limit", 1)?;
    fino::freeze_builtins(&lua)?;
    fino::freeze_builtins(&lua)?;
    fs::write(temp.path().join("helper.luau"), "return {name = 'helper'}")?;
    let exports = module(
        &lua,
        temp.path(),
        r#"
local helper = require("./helper")
local json = require("@fino/json")
return {
    limit = function() return limit end,
    floor = function(n) return math.floor(n) end,
    encode = function() return json.encode({helper.name}) end,
    patch = function() math.floor = function() return 42 end end,
}
"#,
    )?;
    let call = |name: &str| exports.get::<Function>(name);
    assert_eq!(call("encode")?.call::<String>(())?, r#"["helper"]"#);
    // A global the host changes after the module loaded is read again.
    assert_eq!(call("limit")?.call::<i64>(())?, 1);
    lua.globals().set("limit", 2)?;
    assert_eq!(call("limit")?.call::<i64>(())?, 2);

    let error = call("patch")?.call::<()>(()).unwrap_err().to_string();
    assert!(
        error.contains("attempt to modify a readonly table"),
        "{error}"
    );
    // The global table still holds the library itself, and the host may put
    // something else under its name. A module loaded before that keeps the
    // builtin. One loaded while the name is replaced looks it up as it runs.
    let math: Table = lua.globals().raw_get("math")?;
    assert!(math.is_readonly());
    let replacement = lua.create_table()?;
    replacement.set("floor", lua.create_function(|_, ()| Ok(7))?)?;
    lua.globals().set("math", replacement)?;
    assert_eq!(call("floor")?.call::<i64>(1.5)?, 1);
    let late = temp.path().join("late.luau");
    fs::write(
        &late,
        "return {floor = function(n) return math.floor(n) end}",
    )?;
    let late = fino::load_module(&lua, &late)?;
    assert_eq!(late.get::<Function>("floor")?.call::<i64>(1.5)?, 7);
    lua.globals().set("math", &math)?;
    assert_eq!(late.get::<Function>("floor")?.call::<i64>(1.5)?, 1);

    // Luau's fast call runs the builtin without looking `math.floor` up, which
    // is why the library has to stay frozen. Thawing it here shows that path.
    math.set_readonly(false);
    math.set("floor", lua.create_function(|_, ()| Ok(42))?)?;
    assert_eq!(call("floor")?.call::<i64>(1.5)?, 1);
    Ok(())
}

#[test]
fn freezing_keeps_a_metatable_the_host_put_on_a_library() -> mlua::Result<()> {
    let lua = Lua::new();
    let string: Table = lua.globals().get("string")?;
    let math: Table = lua.globals().get("math")?;
    let host = lua.create_table()?;
    host.set("__index", lua.create_function(|_, ()| Ok("host"))?)?;
    string.set_metatable(Some(host.clone()))?;
    fino::freeze_builtins(&lua)?;
    assert_eq!(string.metatable(), Some(host));
    assert_eq!(math.metatable(), None);
    assert!(string.is_readonly() && math.is_readonly());
    let value: String = lua.load("return string.missing .. ('x'):upper()").eval()?;
    assert_eq!(value, "hostX");
    Ok(())
}

#[test]
fn freezing_leaves_the_global_tables_own_metatable_in_place() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let host = lua.create_table()?;
    host.set("__index", lua.create_function(|_, ()| Ok("host default"))?)?;
    lua.globals().set_metatable(Some(host.clone()))?;
    fino::freeze_builtins(&lua)?;
    assert_eq!(lua.globals().metatable(), Some(host));
    let exports = module(
        &lua,
        temp.path(),
        "return {value = function() return math.floor(1.5) .. ' ' .. missing end}",
    )?;
    let value: String = exports.get::<Function>("value")?.call(())?;
    assert_eq!(value, "1 host default");
    Ok(())
}

#[test]
fn a_sandboxed_host_vm_loads_modules_with_or_without_freezing() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let source = "shared = 'live'\nreturn {floor = function(n) return math.floor(n), type(n) end}";
    for freeze_first in [false, true] {
        let lua = Lua::new();
        if freeze_first {
            fino::freeze_builtins(&lua)?;
        }
        lua.sandbox(true)?;
        fino::freeze_builtins(&lua)?;
        let exports = module(&lua, temp.path(), source)?;
        let (floor, kind): (i64, String) = exports.get::<Function>("floor")?.call(1.5)?;
        assert_eq!((floor, kind.as_str()), (1, "number"));
        let error = lua.load("math.floor = nil").exec().unwrap_err().to_string();
        assert!(
            error.contains("attempt to modify a readonly table"),
            "{error}"
        );
    }
    Ok(())
}
