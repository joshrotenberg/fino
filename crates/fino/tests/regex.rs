use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-regex.luau"
);
const RESULT: &str = "first Unicode match, byte offsets, empty match, miss and invalid pattern";

#[test]
fn strict_workload_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let check = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        check.status.success() && check.stderr.is_empty(),
        "{check:?}"
    );
    let run = Command::new(cli).arg(FIXTURE).output()?;
    assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), RESULT);

    let lua = Lua::new();
    let Entry::Script(script) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected a script")
    };
    assert_eq!(script.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn checker_exposes_an_optional_typed_match() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal regex = require('@fino/regex')\n";
    fs::write(
        &path,
        format!(
            "{prefix}local m: regex.Match? = regex.find('x', 'x')\n\
             if m then return string.sub(m.text, m.start, m.finish) end\n\
             for _, each in regex.find_all('x', 'x') do\n\
                 local name: string? = each.groups.name\n\
                 print(string.rep(name or each.groups[1] or '', each.start))\n\
             end\n\
             local upper: string = regex.replace_all('x', 'x', function(match)\n\
                 return string.upper(match.groups.name or match.text)\n\
             end)\n\
             return regex.replace_all('x', upper, '$0')"
        ),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "regex.find(12, 'x')",
        "regex.find('x', false)",
        "local m: regex.Match = regex.find('x', 'y')",
        "assert(regex.find('x', 'x')).start = 1",
        "local n: string = regex.find_all('x', 'x')[1].groups[1]",
        "regex.replace_all('x', 'x', 1)",
        "regex.replace_all('x', 'x', function(match) return match.groups[1] end)",
        "regex.replace_all('x', 'x', function(match) return match.txt end)",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}

#[test]
fn enforces_resource_and_string_limits() -> mlua::Result<()> {
    let lua = Lua::new();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/regex')")?;
    let module = fino::load_module(&lua, &path)?;
    let find: Function = module.raw_get("find")?;

    // A comment makes the source exactly 4 KiB with a small compiled expression.
    let pattern = format!("(?x)x#{}", "a".repeat(4096 - 6));
    let text = format!("{}x", "a".repeat(1024 * 1024 - 1));
    let m: Table = find.call((pattern.as_str(), text.as_str()))?;
    assert_eq!(m.raw_get::<usize>("start")?, text.len());
    assert_eq!(m.raw_get::<usize>("finish")?, text.len());
    assert_eq!(m.raw_get::<String>("text")?, "x");
    assert!(m.is_readonly() && module.is_readonly());

    let bad = Value::String(lua.create_string([0xff])?);
    let valid = Value::String(lua.create_string("a")?);
    for (args, why) in [
        (
            (
                Value::String(lua.create_string(format!("{pattern}a"))?),
                valid.clone(),
            ),
            "pattern exceeds 4 KiB",
        ),
        (
            (
                valid.clone(),
                Value::String(lua.create_string(format!("{text}a"))?),
            ),
            "text exceeds 1 MiB",
        ),
        (
            (
                Value::String(lua.create_string("a{1000000}")?),
                valid.clone(),
            ),
            "size limit",
        ),
        ((bad.clone(), valid.clone()), "pattern must be valid UTF-8"),
        ((valid.clone(), bad), "text must be valid UTF-8"),
        (
            (Value::Boolean(false), valid),
            "expects a pattern string and a text string",
        ),
    ] {
        let error = find.call::<Value>(args).unwrap_err().to_string();
        assert!(
            error.contains("regex.find") && error.contains(why),
            "{error}"
        );
    }

    for (length, limit) in [
        (0, 4194304),
        (256 * 1024, 4194304),
        (512 * 1024, 2097152),
        (text.len(), 1048576),
    ] {
        let error = find
            .call::<Value>((r"(\w{64}){64}", &text[..length]))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!("size limit of {limit} bytes"))
                && error.contains("[A-Za-z0-9_]"),
            "{error}"
        );
    }
    for (pattern, diagnostic) in [
        ("a{2,", "unclosed counted repetition"),
        ("a{4,2}", "invalid repetition count range"),
        ("a{4294967296}", "decimal literal invalid"),
    ] {
        let error = find
            .call::<Value>((pattern, "aaaa"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(diagnostic) && !error.contains("[A-Za-z0-9_]"),
            "{error}"
        );
    }
    let empty: Table = find.call(("", ""))?;
    assert_eq!(
        (
            empty.raw_get::<i32>("start")?,
            empty.raw_get::<i32>("finish")?
        ),
        (1, 0)
    );
    Ok(())
}

/// Run `body` with `regex` and `show`, and return the lines that it showed.
fn lines(body: &str) -> Vec<String> {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("script.luau");
    let source = format!(
        "-- fino: script\n\
         local regex = require('@fino/regex')\n\
         local ctx = ...\n\
         local function show(...) print(table.concat({{...}}, '|')) end\n\
         local function fails(...) print(tostring(select(2, pcall(...)))) end\n\
         {body}"
    );
    fs::write(&path, source).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&path)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let text = String::from_utf8(run.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn groups_are_read_by_number_and_name() {
    assert_eq!(
        lines(
            r#"local m = assert(regex.find([[(?<année>\d+)(-(\d+))?(x*)]], "é 12"))
show(m.start, m.finish, m.text, m.groups[1], m.groups["année"])
show(tostring(m.groups[2]), tostring(m.groups[3]), `<{m.groups[4]}>`, tostring(m.groups[5]))
show(tostring(table.isfrozen(m.groups)), tostring(next(assert(regex.find("a", "a")).groups)))
show(tostring(regex.find("(a)", "b")))"#
        ),
        ["4|5|12|12|12", "nil|nil|<>|nil", "true|nil", "nil"]
    );
}

#[test]
fn json_encodes_a_match_only_when_its_groups_are_a_list_or_empty() {
    assert_eq!(
        lines(
            r#"local json = require("@fino/json")
local function encode(pattern)
    local match = assert(regex.find(pattern, "ab"))
    local ok, text = pcall(json.encode, match)
    show(tostring(ok), if ok then json.encode(match.groups) else tostring(text))
end
encode("a")
encode("(a)(b)")
encode("(a)(x)?")
encode("(x)?(a)")
encode("(?<first>a)")
encode("(a)(?<y>x)?")
encode("(?<y>x)?(a)")
encode("(?<y>x*)(a)")
local match = assert(regex.find("(?<first>a)", "ab"))
show(json.encode(match.text), json.encode({first = match.groups.first}))"#
        ),
        [
            "true|{}",
            r#"true|["a","b"]"#,
            r#"true|["a"]"#,
            "false|json.encode: expected a dense array without extra fields",
            "false|json.encode: expected a dense array without extra fields",
            r#"true|["a"]"#,
            "false|json.encode: expected a dense array without extra fields",
            "false|json.encode: expected a dense array without extra fields",
            r#""a"|{"first":"a"}"#,
        ]
    );
}

#[test]
fn every_match_is_found_from_left_to_right() {
    assert_eq!(
        lines(
            r#"local function all(pattern, text)
    local parts = {}
    for _, m in regex.find_all(pattern, text) do
        table.insert(parts, `{m.start}-{m.finish}{m.text}`)
    end
    show(#parts, table.unpack(parts))
end
all("β[0-9]", "β4, é, β7")
all("x*", "axβx")
all("(x*)", "axβx")
all("", "")
all("^a", "aa")
all("(?m)^.*$", "a\n\nb")
all("z", "a")
-- A later search still sees the text before it.
all([[\bb]], "ab b")"#
        ),
        [
            "2|1-3β4|10-12β7",
            "3|1-0|2-2x|5-5x",
            "3|1-0|2-2x|5-5x",
            "1|1-0",
            "1|1-1a",
            "3|1-1a|3-2|4-4b",
            "0",
            "1|4-4b",
        ]
    );
}

#[test]
fn templates_replace_every_match() {
    assert_eq!(
        lines(
            r#"show(regex.replace_all([[(?<a>\w)(-)?(\w)]], "éb c-d", "[${a}$2${3}$$$0]"))
show(regex.replace_all("x*", "axβx", "-"))
show(regex.replace_all("(b)", "abc", "${1}0"))
show(regex.replace_all("b", "abc", ""), regex.replace_all("z", "abc", "$0"))
show(#regex.replace_all("b", "abc", "\xFF\0"))
for _, bad in {"$1", "$01x", "${1", "${b}", "${}", "$b", "$", "5 $ 3", "$99999999999999999999"} do
    fails(regex.replace_all, "b", "zzz", bad)
end"#
        ),
        [
            "[éb$éb] [c-d$c-d]",
            "-a-β-",
            "ab0c",
            "ac|abc",
            "4",
            r#"regex.replace_all: the pattern has no group "1" for the replacement"#,
            r#"regex.replace_all: the pattern has no group "01" for the replacement"#,
            "regex.replace_all: the replacement has ${ without }",
            r#"regex.replace_all: the pattern has no group "b" for the replacement"#,
            r#"regex.replace_all: the pattern has no group "" for the replacement"#,
            "regex.replace_all: a $ in the replacement needs a group, as in $1 or ${name}. Write $$ for a dollar sign",
            "regex.replace_all: a $ in the replacement needs a group, as in $1 or ${name}. Write $$ for a dollar sign",
            "regex.replace_all: a $ in the replacement needs a group, as in $1 or ${name}. Write $$ for a dollar sign",
            r#"regex.replace_all: the pattern has no group "99999999999999999999" for the replacement"#,
        ]
    );
}

#[test]
fn functions_replace_every_match() {
    assert_eq!(
        lines(
            r#"local task = require("@fino/task")
show(regex.replace_all("(β)|x", "aβxc", function(match)
    return `<{match.start}{match.groups[1] or "$1"}>`
end))
show(regex.replace_all("x*", "axβx", function() return "-" end))
show(regex.replace_all("z", "abc", function() error("not called") end))
-- The function can wait, and its error is the same value outside.
task.scope(ctx, function(scope)
    show(regex.replace_all("b", "abc", function(match)
        scope.wait(0.001)
        return string.upper(match.text)
    end))
end)
local problem = {}
local ok, caught = pcall(regex.replace_all, "b", "abc", function() error(problem) end)
show(tostring(ok), tostring(caught == problem))
fails(regex.replace_all, "b", "abc", function() return nil end)
fails(regex.replace_all, "b", "abc", function() return 1 end)
fails(regex.replace_all, "[", "abc", function() return "" end)
fails(regex.replace_all, "b", "abc", 1)
fails(regex.replace_all, "b", "abc")
fails(regex.find_all, "b")"#
        )
        .into_iter()
        .filter(|line| !line.starts_with(' ') && !line.is_empty() && line != "[" && line != "^")
        .collect::<Vec<_>>(),
        [
            "a<2β><4$1>c",
            "-a-β-",
            "abc",
            "aBc",
            "false|true",
            "regex.replace_all: the function returned nil for the match at byte 2, expected a string",
            "regex.replace_all: the function returned number for the match at byte 2, expected a string",
            "regex.replace_all: regex parse error:",
            "error: unclosed character class",
            "regex.replace_all expects a pattern string, a text string and a replacement string or function",
            "regex.replace_all expects a pattern string, a text string and a replacement string or function",
            "regex.find_all expects a pattern string and a text string",
        ]
    );
}

#[test]
fn results_are_limited() {
    assert_eq!(
        lines(
            r#"local half = string.rep("a", 500000)
show(#regex.find_all("a", half))
fails(regex.find_all, "a", half .. "a")
fails(regex.find_all, "(a)", string.rep("a", 250001))
fails(regex.replace_all, "a", half .. "a", function() return "" end)
fails(regex.find, string.rep("(a)?", 101), "a")
show(#assert(regex.find(string.rep("(a)?", 100), "ab")).groups)
-- Nested groups repeat the text.
fails(regex.find, string.rep("(", 17) .. "a+" .. string.rep(")", 17), string.rep("a", 2 ^ 20))
-- A template has no list of matches, so only its result is limited.
show(#regex.replace_all("a", string.rep("a", 2 ^ 20), string.rep("b", 16)))
fails(regex.replace_all, "a", string.rep("a", 2 ^ 20), string.rep("b", 17))
fails(regex.replace_all, "a+", string.rep("a", 2 ^ 20), string.rep("$0", 17))
fails(regex.replace_all, "a", "a", string.rep("b", 2 ^ 20 + 1))
local large = string.rep("b", 2 ^ 20)
fails(regex.replace_all, "a", string.rep("a", 17), function() return large end)"#
        ),
        [
            "500000",
            "regex.find_all: more than 500000 matches and groups",
            "regex.find_all: more than 500000 matches and groups",
            "regex.replace_all: more than 500000 matches and groups",
            "regex.find: pattern has more than 100 groups. Write (?:...) for a group that you do not read.",
            "1",
            "regex.find: matches and groups exceed 16 MiB",
            "16777216",
            "regex.replace_all: result exceeds 16 MiB",
            "regex.replace_all: result exceeds 16 MiB",
            "regex.replace_all: replacement exceeds 1 MiB",
            "regex.replace_all: result exceeds 16 MiB",
        ]
    );
}

#[test]
fn a_deadline_ends_a_long_search() {
    // Each search reads to the end of the text and matches one byte.
    assert_eq!(
        lines(
            r#"local task = require("@fino/task")
local text = string.rep("a", 2 ^ 20)
for _, run in {regex.find_all, function(p, t) return regex.replace_all(p, t, "") end} do
    fails(task.with_timeout, ctx, 0.2, function() run(".*[^a]|a", text) end)
end"#
        ),
        [
            "evaluation deadline exceeded",
            "evaluation deadline exceeded"
        ]
    );
}
