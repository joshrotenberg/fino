//! The `fino` command freezes Luau's builtins so modules run on the VM's fast
//! paths. Replacing a builtin raises an error where it used to take effect.
//! Script globals, `print`, `require` and host globals stay live.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use fino::mlua::{self, Function, Lua, Table, Value};

fn run(root: &Path, source: &str) -> Output {
    let entry = root.join("main.luau");
    fs::write(&entry, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&entry)
        .output()
        .unwrap()
}

#[test]
fn the_cli_rejects_assignments_to_builtins() {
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
            "_G.math = {floor = function() return 42 end}\nprint(math.floor(1.5))",
            "cannot assign to the builtin global 'math': Fino's builtins are read-only",
        ),
        (
            "_G.type = function() return 'patched' end\nprint(type(1))",
            "cannot assign to the builtin global 'type': Fino's builtins are read-only",
        ),
        (
            "setmetatable(_G, {})",
            "cannot change a protected metatable",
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
        String::from_utf8_lossy(&output.stdout),
        "[2,\"set through _G\",\"set through _G\",\"wrapped from the helper\",42,5,\"sibling\",\"string\",true]\n"
    );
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
        String::from_utf8_lossy(&output.stdout),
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
    assert_eq!(String::from_utf8_lossy(&output.stdout), "xAbb\tnil\n");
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
    assert_eq!(String::from_utf8_lossy(&output.stdout), "true\ttrue\t3\n");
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
fn a_frozen_host_vm_reports_builtin_assignments_and_keeps_host_globals_live() -> mlua::Result<()> {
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
    let error = lua
        .globals()
        .set("math", lua.create_table()?)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("cannot assign to the builtin global 'math'"),
        "{error}"
    );
    let math: Table = lua.globals().get("math")?;
    assert!(math.is_readonly());
    assert_eq!(lua.globals().raw_get::<Value>("math")?, Value::Nil);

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
fn freezing_refuses_a_global_table_that_already_has_a_metatable() -> mlua::Result<()> {
    let lua = Lua::new();
    lua.globals().set_metatable(Some(lua.create_table()?))?;
    let error = fino::freeze_builtins(&lua).unwrap_err().to_string();
    assert!(error.contains("already has a metatable"), "{error}");
    assert_eq!(lua.load("return math.floor(1.5)").eval::<i64>()?, 1);
    Ok(())
}
