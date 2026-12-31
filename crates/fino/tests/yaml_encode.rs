use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Lua},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-yaml-encode.luau"
);
const RESULT: &str = "changed configuration, quoted text, empty list and null";

#[test]
fn strict_fixture_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    for args in [vec!["check", FIXTURE], vec![FIXTURE]] {
        let out = Command::new(cli).args(&args).output()?;
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        if args.len() == 1 {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), RESULT);
        }
    }
    let lua = Lua::new();
    let Entry::Script(entry) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected a script")
    };
    assert_eq!(entry.call::<String>(())?, RESULT);
    Ok(())
}

/// Run `body` with `yaml`, the null of `json`, and helpers that raise.
fn run(body: &str) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("encode.luau");
    let source = format!(
        r#"
local yaml = require("@fino/yaml")
local json = require("@fino/json")
local function writes(value, expected)
    local text = yaml.encode(value)
    if text ~= expected then
        error(string.format("expected %q, got %q", expected, text), 2)
    end
end
-- `text` is written as `expected`, as a value, an item and a key, and reads back.
local function text(value, expected)
    writes(value, `{{expected}}\n`)
    writes({{value}}, `- {{expected}}\n`)
    writes({{[value] = 1}}, `{{expected}}: 1\n`)
    assert(yaml.decode(yaml.encode(value)) == value)
    assert(yaml.decode(yaml.encode({{[value] = value}}))[value] == value)
end
local function problem(value)
    local ok, message = pcall(yaml.encode, value)
    assert(not ok, "expected an error")
    -- Only the fino command leaves out the prefix and the traceback.
    return (string.gsub(string.match(tostring(message), "[^\n]+"), "^runtime error: ", ""))
end
local function fails(value, expected)
    local message = problem(value)
    if message ~= `yaml.encode: {{expected}}` then
        error(`expected {{expected}}, got {{message}}`, 2)
    end
end
{body}
return {{}}"#
    );
    fs::write(&path, source).unwrap();
    if let Err(error) = fino::load_module(&Lua::new(), &path) {
        panic!("{error}");
    }
}

#[test]
fn text_is_quoted_where_a_parser_would_read_something_else() {
    run(r##"
for _, value in {
    -- YAML 1.1 and 1.2 booleans and nulls, in any case.
    "true", "False", "yes", "No", "on", "OFF", "y", "N", "null", "Null", "~", "",
    -- Numbers, including octal, base 60 and the forms with underscores.
    -- Some parsers take a number without digits before its exponent.
    "e07", "E-7", ".e5", ".E+7", ".e-2", "e1_0", "_1", "._1", ".5e3",
    "1", "1.0", "-1", "+1", "010", "0x1f", "0o17", "1e3", ".5", ".inf", "-.INF", ".nan", "1_000", "12:30:45",
    "1.2.3",
    -- Dates, and the merge and default keys of YAML 1.1.
    "2026-12-30", "2026-12-30T10:00:00Z", "<<", "=",
    -- The start of something else.
    "- a", "-", "---", "...", "? a", ": a", "a: b", "a:", "a #b", "#a", "&a", "*a", "!a", "!!str a", "|", ">",
    "%YAML", "@a", "`a`", "[a]", "{a}", ", a", "'a'",
    -- Spaces that a plain value loses.
    " a", "a ", " ",
} do
    text(value, `"{value}"`)
end
for _, value in {
    "a", "a b", "_a", "/usr/bin", "./build", "../a", ".github", "https://example.com/a?b=c#d", "a:b", "a#b", "a, b",
    "a [b] {c}", "it's", 'say "hi"', "\\d+", "nullable", "yes please", "é", "雪", "😀", "$HOME", "(a)", "a - b", "e", ".e", ".e5x", "beef",
} do
    text(value, value)
end
text('"a"', [["\"a\""]])
text("a\\: b", [["a\\: b"]])
text("a\tb", [["a\tb"]])
text("a\rb\0\u{7f}\u{85}\u{a0}\u{2028}\u{feff}\u{ffff}", [["a\rb\u0000\u007F\u0085\u00A0\u2028\uFEFF\uFFFF"]])
"##);
}

#[test]
fn text_with_line_breaks_is_a_block_where_it_can_be() {
    run(r##"
local function block(value, expected)
    writes(value, expected)
    for _, holder in {{value}, {{value}}, {a = value, b = 1}, {{a = value}, 1}, {a = {b = value}}} do
        local again = yaml.decode(yaml.encode(holder))
        assert(yaml.encode(again) == yaml.encode(holder))
    end
    assert(yaml.decode(expected) == value)
end
block("a\nb\n", "|\n  a\n  b\n")
block("a\nb", "|-\n  a\n  b\n")
block("a\n\n\n", "|+\n  a\n\n\n")
block("\na\n", "|\n\n  a\n")
block("a\n\n  b \n\tc: #\n", "|\n  a\n\n    b \n  \tc: #\n")
block("# a\n---\n...\n- b\n", "|\n  # a\n  ---\n  ...\n  - b\n")
-- The first line sets the indent, and a block holds no escapes.
block(" a\nb", '" a\\nb"\n')
block("\n\ta\n", '"\\n\\ta\\n"\n')
block("\n", '"\\n"\n')
block("\n \n", '"\\n \\n"\n')
block("a\r\nb\r\n", '"a\\r\\nb\\r\\n"\n')
block("a\nb\0", '"a\\nb\\u0000"\n')
writes({run = "a\nb\n", steps = {"c\nd", {e = "f\n"}}}, [[
run: |
  a
  b
steps:
  - |-
    c
    d
  - e: |
      f
]])
writes({["a\nb"] = 1}, '"a\\nb": 1\n')
"##);
}

#[test]
fn numbers_keep_their_value_and_type() {
    run(r#"
local function number(value, expected)
    writes({value}, `- {expected}\n`)
    local again = yaml.decode(expected)
    assert(again == value and 1 / again == 1 / value)
end
number(0, "0")
number(-0, "-0.0")
number(8080, "8080")
number(-1.5, "-1.5")
number(0.1, "0.1")
number(2 ^ 53 - 1, "9007199254740991")
number(2 ^ 53, "9007199254740992.0")
-- YAML 1.1 reads 1e22 as text.
number(1e22, "1.0e+22")
number(-1.5e300, "-1.5e+300")
number(5e-324, "5.0e-324")
number(2 ^ 1023 * (2 - 2 ^ -52), "1.7976931348623157e+308")
for _, value in {0 / 0, math.huge, -math.huge} do
    fails({a = {value}}, '$["a"][1]: numbers must be finite')
end
writes(true, "true\n")
writes({yaml.null, false}, "- null\n- false\n")
"#);
}

#[test]
fn keys_are_sorted_and_collections_nest() {
    run(r#"
writes({b = 1, a = 2, B = 3, ["é"] = 4, a1 = 5, ["10"] = 6, ["9"] = 7}, [[
"10": 6
"9": 7
B: 3
a: 2
a1: 5
b: 1
é: 4
]])
writes({{1, {2, {}}}, {a = {b = {c = 3}}, d = {{e = {4}}}}, "f"}, [[
- - 1
  - - 2
    - {}
- a:
    b:
      c: 3
  d:
    - e:
        - 4
- f
]])
-- An empty list stays a list where a script or a document made it.
writes({}, "{}\n")
writes(yaml.array(), "[]\n")
writes({a = yaml.array({} :: {string}), b = {}}, "a: []\nb: {}\n")
writes(yaml.decode("a: []\nb: {}\nc: [[], {}]"), "a: []\nb: {}\nc:\n  - []\n  - {}\n")
local emptied = yaml.decode("- 1")
table.remove(emptied)
writes(emptied, "[]\n")
-- The same table twice is not a cycle.
local shared = {1}
writes({a = shared, b = shared}, "a:\n  - 1\nb:\n  - 1\n")
-- A parser looks for the colon after a key in the next 1024 characters only.
local long = string.rep("k", 5000)
local value = {[long] = {a = 1}, [string.rep(":", 1100)] = "b", z = {{[long] = 1}}}
local again = yaml.decode(yaml.encode(value))
assert(again[long].a == 1 and again[string.rep(":", 1100)] == "b" and again.z[1][long] == 1)
writes({[long] = 1}, `? {long}\n: 1\n`)
"#);
}

#[test]
fn values_that_yaml_cannot_hold_are_refused_with_their_path() {
    run(r#"
fails({jobs = {{run = print}}}, '$["jobs"][1]["run"]: cannot encode function')
fails(nil, "$: cannot encode nil")
fails({a = buffer.create(1)}, '$["a"]: cannot encode buffer')
fails({a = json.null}, '$["a"]: cannot encode json.null, use yaml.null')
fails({a = {1, 2, name = "mixed"}}, '$["a"]: expected a dense array without extra fields')
fails({a = {[1] = 1, [3] = 3}}, '$["a"]: expected a dense array without extra fields')
fails({a = {[true] = 1}}, '$["a"]: expected a string key or positive array index')
fails({a = "\xFF"}, '$["a"]: text must be valid UTF-8')
fails({a = {["\xFF"] = 1}}, '$["a"]: table key must be valid UTF-8')
local cyclic = {}
cyclic.a = {cyclic}
fails(cyclic, '$["a"][1]: cyclic table')

local function nested(depth)
    local value = 1
    for _ = 1, depth do
        value = {value}
    end
    return value
end
assert(yaml.encode(yaml.decode(yaml.encode(nested(64)))) == yaml.encode(nested(64)))
assert(string.find(problem(nested(65)), "]: nesting exceeds 64 collections", 1, true))

local half = string.rep("a", 2 ^ 23)
assert(#yaml.encode({half, string.rep("a", 2 ^ 23 - 6)}) == 2 ^ 24)
local limit = "yaml.encode: document exceeds 16 MiB"
for _, value in {{half, half}, string.rep("\0", 2 ^ 22), string.rep("a", 2 ^ 24)} do
    assert(problem(value) == limit)
end
local many = table.create(3000000, {})
assert(problem(many) == "yaml.encode: document has more than 3000000 lists, maps and keys")
table.remove(many)
assert(#yaml.encode(many) == 2999999 * 5)
-- Shared tables are written again each time, so this would never end.
local twice = {1}
for _ = 1, 60 do
    twice = {twice, twice}
end
assert(problem(twice) == limit)
"#);
}

#[test]
fn a_map_can_have_more_keys_than_luas_stack_has_room_for() {
    run(r#"
local map = {}
for index = 1, 1100000 do
    map[string.format("k%07d", index)] = 1
end
local text = yaml.encode({map = map})
assert(#text == #"map:\n" + 1100000 * #"  k0000001: 1\n")
assert(string.sub(text, 1, 32) == "map:\n  k0000001: 1\n  k0000002: 1")
assert(string.sub(text, -14) == "  k1100000: 1\n")
"#);
}
