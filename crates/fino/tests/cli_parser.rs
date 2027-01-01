//! `@fino/cli`: what `fino check` reports about a description, what the parser
//! accepts, and the same script as a file, a project task, a built app and in a
//! Rust host.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

fn fino(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .env_remove("LEVEL")
        .args(args)
        .output()
        .unwrap()
}

/// `print` ends its lines with CRLF on Windows.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// The error messages of `fino check`, with their line and column.
fn errors(mode: &str, body: &str) -> Vec<(u64, u64, String)> {
    let dir = tempfile::tempdir().unwrap();
    let source =
        format!("{mode}\nlocal cli = require(\"@fino/cli\")\nlocal ctx, argv = ...\n{body}\n");
    fs::write(dir.path().join("entry.luau"), source).unwrap();
    let output = fino(dir.path(), &["check", "--json", "entry.luau"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["severity"] == "error")
        .map(|diagnostic| {
            let start = &diagnostic["range"]["start"];
            (
                start["line"].as_u64().unwrap(),
                start["column"].as_u64().unwrap(),
                diagnostic["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

const SETTINGS: &str =
    "Accepted settings: default, env, help, optional, placeholder, required, short.";

#[test]
fn the_checker_reports_a_mistake_in_a_description_once_and_where_it_is() {
    // Each value also has a use, which must not add an error of its own.
    for (value, expected) in [
        (
            "cli.integer({defualt = 1})",
            format!("Unknown setting 'defualt'. {SETTINGS}"),
        ),
        (
            "cli.integer({default = 'a'})",
            "Setting 'default' must be a number.".to_owned(),
        ),
        (
            "cli.string({default = 1})",
            "Setting 'default' must be a string.".to_owned(),
        ),
        (
            "cli.string({short = 1})",
            "Setting 'short' must be a string.".to_owned(),
        ),
        (
            "cli.string({required = 'yes'})",
            "Setting 'required' must be true.".to_owned(),
        ),
        (
            "cli.string({optional = true, default = argv[1] :: string?})",
            "Settings 'default' and 'optional' exclude each other.".to_owned(),
        ),
        (
            "cli.string({required = true, default = 'a'})",
            "Settings 'required' and 'default' exclude each other.".to_owned(),
        ),
        (
            "cli.flag({default = true})",
            "Unknown setting 'default'. A flag accepts help and short.".to_owned(),
        ),
        (
            "cli.flag({help = ''} :: {help: string} & {default: string})",
            "Unknown setting 'default'. A flag accepts help and short.".to_owned(),
        ),
        (
            "cli.choice({'json', 'text'}, {})",
            "A choice takes names with help texts, as in {json = \"One object per line\"}."
                .to_owned(),
        ),
        (
            "cli.choice({json = ''}, {shrot = 'j'})",
            format!("Unknown setting 'shrot'. {SETTINGS}"),
        ),
        (
            "cli.list(cli.string({default = 'a'}))",
            "A list takes no 'default' setting: without a value it is empty.".to_owned(),
        ),
        (
            "cli.list(cli.flag({}))",
            "A list takes one value, such as cli.string({}), not a flag.".to_owned(),
        ),
        (
            "cli.list(cli.list(cli.string({})))",
            "A list takes one value, such as cli.string({}), not a list.".to_owned(),
        ),
        (
            "cli.custom(function(text: string): number | 'auto' return 'auto' end, {default = true})",
            "Setting 'default' must be a number or a string.".to_owned(),
        ),
        (
            "cli.custom(function(text: string): {year: number} return {year = 1} end, {default = '2026'})",
            "Setting 'default' must be a table.".to_owned(),
        ),
        (
            "cli.string({['a\\27[31m\\n'] = 1})",
            format!("Unknown setting 'a\\27[31m\\10'. {SETTINGS}"),
        ),
        (
            "cli.list({})",
            "A list takes one value, such as cli.string({}).".to_owned(),
        ),
        (
            "cli.custom(string.upper, {hlep = ''})",
            format!("Unknown setting 'hlep'. {SETTINGS}"),
        ),
    ] {
        for (body, line, column) in [
            (
                format!(
                    "local args = cli.parse(ctx, argv, {{name = 't', options = {{\n    value = {value},\n}}}})\nprint(args.value)"
                ),
                5,
                13,
            ),
            (
                format!(
                    "local value = {value}\nprint(cli.parse(ctx, argv, {{name = 't', arguments = {{value = value}}}}).value)"
                ),
                4,
                15,
            ),
            (
                format!(
                    "local run = cli.command({{options = {{value = {value}}}}})\nlocal function go(args: cli.Args<typeof(run)>) print(args.value) end\nlocal command = cli.parse(ctx, argv, {{name = 't', commands = {{run = run}}}}).command\ngo(command.args)"
                ),
                4,
                45,
            ),
        ] {
            for mode in ["--!strict", "--!nonstrict"] {
                let expected = [(line, column, expected.clone())];
                assert_eq!(errors(mode, &body), expected, "{mode}\n{body}");
            }
        }
    }
}

#[test]
fn the_checker_reports_a_mistake_in_the_command_line_table() {
    let fields = "about, arguments, commands, options";
    for (spec, expected) in [
        (
            "{options = {}}",
            vec!["The command line needs a 'name', which the help and the errors show.".to_owned()],
        ),
        (
            "{name = 't', option = {}}",
            vec![format!(
                "Unknown field 'option'. Accepted fields: {fields}, name, version."
            )],
        ),
        (
            "{name = 't', arguments = {a = cli.string({})}, options = {a = cli.string({})}}",
            vec!["'a' is declared twice.".to_owned()],
        ),
        (
            "{name = 't', options = {help = cli.flag({}), a = 'x'}}",
            vec![
                "'a' must come from a function such as cli.string.".to_owned(),
                "'help' cannot be declared, because --help prints it.".to_owned(),
            ],
        ),
        (
            "{name = 't', commands = {a = cli.command({name = 'b'})}}",
            vec![format!("Unknown field 'name'. Accepted fields: {fields}.")],
        ),
        (
            "{name = 't', arguments = {cli.string({}), cli.string({})}}",
            vec![
                "'arguments' must be a table from names to values, as in {file = cli.string({})}."
                    .to_owned(),
            ],
        ),
        (
            "{name = 't', about = 1}",
            vec!["'about' must be a string.".to_owned()],
        ),
    ] {
        for call in [
            format!("cli.parse(ctx, argv, {spec})"),
            format!("cli.try_parse(argv, {spec})"),
        ] {
            let found = errors(
                "--!strict",
                &format!("local result = {call}\nprint(result, ctx)"),
            );
            let messages: Vec<_> = found.iter().map(|error| error.2.clone()).collect();
            assert_eq!(messages, expected, "{call}");
            assert!(
                found.iter().all(|error| (error.0, error.1) == (4, 16)),
                "{found:?}"
            );
        }
    }
}

#[test]
fn the_checker_knows_the_type_of_each_value() {
    let spec = "local run = cli.command({
    arguments = {target = cli.string({}), rest = cli.list(cli.integer({}))},
    options = {force = cli.flag({})},
})
local args = cli.parse(ctx, argv, {
    name = 't',
    arguments = {place = cli.string({})},
    options = {
        limit = cli.integer({default = 1}),
        since = cli.string({}),
        until_day = cli.string({required = true}),
        format = cli.choice({json = '', text = ''}, {default = 'json'}),
        size = cli.custom(function(text: string) return {width = #text} end, {}),
    },
    commands = {run = run, stop = cli.command({})},
})
local command = args.command
";
    let accepted = "local limit: number, since: string?, until_day: string = args.limit, args.since, args.until_day
local format: 'json' | 'text', size: {width: number}?, place: string = args.format, args.size, args.place
print(limit, since, until_day, format, size, place)
if command.name == 'run' then
    local target: string, rest: {number}, force: boolean = command.args.target, command.args.rest, command.args.force
    print(target, rest, force)
end";
    assert_eq!(errors("--!strict", &format!("{spec}{accepted}")), []);
    for (body, expected) in [
        ("print(args.limt)", "Key 'limt' not found in table"),
        (
            "local limit: string = args.limit\nprint(limit)",
            "Expected this to be 'string', but got 'number'",
        ),
        (
            "local since: string = args.since\nprint(since)",
            "Expected this to be 'string', but got 'string?'",
        ),
        (
            "local format: 'json' = args.format\nprint(format)",
            "Expected this to be '\"json\"', but got '\"json\" | \"text\"'",
        ),
        (
            "print(if args.size then args.size.height else 0)",
            "Key 'height' not found in table '{ width: number }'",
        ),
        ("print(command.args.target)", "Key 'target' is missing from"),
        (
            "if command.name == 'stop' then print(command.args.target) end",
            "Key 'target' not found in table",
        ),
    ] {
        let found = errors("--!strict", &format!("{spec}{body}"));
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(found[0].2.starts_with(expected), "{body}: {found:?}");
    }
}

#[test]
fn the_checker_accepts_a_default_of_any_kind_that_the_reader_returns() {
    let body =
        "local function level(text: string): number | 'auto' return tonumber(text) or 'auto' end
local function maybe(text: string): number? return tonumber(text) end
local function anything(text: string): any return text end
local loose: any = {}
local base: {help: string} & {default: string} = {help = '', default = 'a'}
local args = cli.parse(ctx, argv, {name = 't', options = {
    first = cli.custom(level, {default = 3}),
    second = cli.custom(level, {default = 'auto'}),
    third = cli.custom(maybe, {default = 1}),
    fourth = cli.custom(anything, {default = true}),
    fifth = loose,
    sixth = cli.list(loose),
    seventh = if ctx then cli.flag({}) else cli.flag({short = 's'}),
    eighth = cli.list(if ctx then cli.string({}) else cli.string({help = 'x'})),
    ninth = cli.string(base),
    tenth = cli.flag(if ctx then {help = 'a'} else {help = 'b'}),
}})
local first: number | 'auto', second: number | 'auto' = args.first, args.second
print(first, second, args.third, args.fourth, args.fifth.x, args.sixth, args.seventh)
local ninth: string = args.ninth
print(ninth, args.eighth, args.tenth)
local eleventh: string = cli.parse(ctx, argv, {name = 't', arguments = {a = cli.string(if ctx then {help = 'a'} else {help = 'b'})}}).a
print(eleventh)
local filled = {}
for _, name in {'a', 'b'} do
    filled[name] = cli.string({})
end
local either = if ctx then {a = cli.flag({})} else {a = cli.flag({}), b = cli.flag({})}
local perhaps: typeof(either)? = nil
local typed: {[string]: any} = {}
print(cli.parse(ctx, argv, {name = 't', options = loose}).whatever)
print(cli.parse(ctx, argv, {name = 't', options = filled}).a)
print(cli.parse(ctx, argv, {name = 't', options = either}).a)
print(cli.parse(ctx, argv, {name = 't', arguments = perhaps}).a)
print(cli.parse(ctx, argv, {name = 't', options = typed}).a)
-- A type that contains itself, under the names that a result of `try_parse` has.
type Node = {kind: string, args: Node}
local function node(text: string): Node return anything(text) end
print(cli.parse(ctx, argv, {name = 't', options = {kind = cli.string({}), args = cli.custom(node, {required = true})}}).kind)";
    for mode in ["--!strict", "--!nonstrict"] {
        assert_eq!(errors(mode, body), []);
    }
}

#[test]
fn a_setting_that_can_be_nil_gives_a_value_that_can_be_nil() {
    for (section, settings, optional) in [
        ("options", "default = text", true),
        ("arguments", "default = text", true),
        ("options", "required = yes", true),
        ("arguments", "optional = yes", true),
        ("arguments", "required = yes", false),
        ("options", "default = 'a', env = text", false),
        ("options", "help = text, default = 'a'", false),
        (
            "options",
            "default = text, required = if text then nil else true",
            true,
        ),
    ] {
        let body = format!(
            "local text: string?, yes: true? = argv[1], nil
local value: string = cli.parse(ctx, argv, {{name = 't', {section} = {{a = cli.string({{{settings}}})}}}}).a
print(value)"
        );
        let found = errors("--!strict", &body);
        if optional {
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(
                found[0].2.contains("but got 'string?'"),
                "{body}: {found:?}"
            );
        } else {
            assert_eq!(found, [], "{body}");
        }
    }
}

/// A command as a whole usage line, and options after `--`.
#[test]
fn a_command_gets_what_its_parent_read_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"local cli = require("@fino/cli")
local ctx, argv = ...
local add = cli.command({
    arguments = {url = cli.string({}), depth = cli.integer({optional = true}), rest = cli.list(cli.string({}))},
    options = {quiet = cli.flag({short = "q"})},
})
local args = cli.parse(ctx, argv, {
    name = "remote",
    arguments = {place = cli.string({})},
    options = {token = cli.string({required = true}), verbose = cli.flag({short = "v"})},
    commands = {add = add},
})
local got = args.command.args
print(args.place, got.url, got.depth, table.concat(got.rest, ","), got.quiet)
"#;
    fs::write(dir.path().join("remote.luau"), source).unwrap();
    let usage = "usage: remote [OPTIONS] --token TOKEN PLACE";
    for (args, status, expected) in [
        (
            vec!["here", "add"],
            2,
            format!(
                "remote: URL is required\n{usage} add [OPTIONS] URL [DEPTH] [REST...]\ntry 'remote here add --help'\n"
            ),
        ),
        (
            vec!["-v=3"],
            2,
            format!("remote: --verbose takes no value\n{usage} COMMAND\ntry 'remote --help'\n"),
        ),
        (
            vec!["-vnew"],
            2,
            format!(
                "remote: unknown option '-n' in '-vnew'\n{usage} COMMAND\ntry 'remote --help'\n"
            ),
        ),
        (
            vec!["--token=1", "--", "-here", "add", "--quiet", "-5", "-q"],
            0,
            "-here\t--quiet\t-5\t-q\tfalse\n".to_owned(),
        ),
        (
            vec!["--token=1", "here", "add", "-q", "--", "-u"],
            0,
            "here\t-u\tnil\t\ttrue\n".to_owned(),
        ),
    ] {
        let output = fino(dir.path(), &[&["remote.luau"], args.as_slice()].concat());
        assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
        assert_eq!(
            text(&output.stdout) + &text(&output.stderr),
            expected,
            "{args:?}"
        );
    }
}

#[test]
fn the_command_that_an_error_suggests_prints_the_help() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"local cli = require("@fino/cli")
local ctx, argv = ...
local up = cli.command({about = "Go up", arguments = {revision = cli.string({})}})
cli.parse(ctx, argv, {
    name = "deploy",
    arguments = {target = cli.choice({staging = "", prod = ""}, {}), copies = cli.integer({}), directory = cli.string({})},
    commands = {up = up},
})
"#;
    fs::write(dir.path().join("deploy.luau"), source).unwrap();
    for (words, hint) in [
        (
            vec!["prod", "3", "src/a-b"],
            "deploy prod 3 src/a-b up --help",
        ),
        (
            vec!["prod", "-3", "a \"$b\""],
            r#"deploy prod -3 "a \"\$b\"" up --help"#,
        ),
        // After `--` no word asks for help.
        (vec!["--", "prod", "3", "-x"], "deploy --help"),
    ] {
        let output = fino(
            dir.path(),
            &[&["deploy.luau"], words.as_slice(), &["up"]].concat(),
        );
        assert_eq!(output.status.code(), Some(2), "{words:?}: {output:?}");
        let message = text(&output.stderr);
        assert!(
            message.starts_with("deploy: REVISION is required\n"),
            "{message}"
        );
        assert!(message.ends_with(&format!("\ntry '{hint}'\n")), "{message}");
        if words[0] != "--" {
            let suggested = [&["deploy.luau"], words.as_slice(), &["up", "--help"]].concat();
            let output = fino(dir.path(), &suggested);
            assert!(output.status.success(), "{suggested:?}: {output:?}");
            assert!(text(&output.stdout).starts_with("Go up\n"), "{output:?}");
        }
    }
}

/// A script with every kind of value. It prints what it got as sorted JSON.
const TOOL: &str = r#"--!strict
local cli = require("@fino/cli")
local json = require("@fino/json")
local ctx, argv = ...

local function even(text: string): number
    local value = tonumber(text) or 1
    if value % 2 == 1 then
        error(`'{text}' is not even`, 0)
    end
    return value
end

local args = cli.parse(ctx, argv, {
    name = "tool",
    version = "1.2",
    arguments = {
        first = cli.string({}),
        second = cli.integer({optional = true}),
        rest = cli.list(cli.string({})),
    },
    options = {
        verbose = cli.flag({short = "v"}),
        dry_run = cli.flag({short = "d"}),
        limit = cli.integer({short = "n"}),
        ratio = cli.number({short = "r"}),
        level = cli.choice({low = "", high = ""}, {env = "LEVEL", default = "low"}),
        tag = cli.list(cli.string({short = "t"})),
        even = cli.custom(even, {short = "i"}),
    },
})
print(json.encode(args))
"#;

fn values(changes: &[(&str, Value)]) -> Value {
    let mut expected = serde_json::json!({
        "first": "a", "rest": [], "verbose": false, "dry_run": false, "level": "low", "tag": [],
    });
    for (name, value) in changes {
        expected[*name] = value.clone();
    }
    expected
}

#[test]
fn the_parser_accepts_the_usual_forms() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tool.luau"), TOOL).unwrap();
    assert!(fino(dir.path(), &["check", "tool.luau"]).status.success());
    for (args, changes) in [
        (vec!["a"], vec![]),
        (vec!["--limit", "3", "a"], vec![("limit", 3.into())]),
        (vec!["--limit=3", "a"], vec![("limit", 3.into())]),
        (vec!["-n", "3", "a"], vec![("limit", 3.into())]),
        (vec!["-n3", "a"], vec![("limit", 3.into())]),
        (vec!["-n=3", "a"], vec![("limit", 3.into())]),
        (
            vec!["a", "-vdn3"],
            vec![
                ("limit", 3.into()),
                ("verbose", true.into()),
                ("dry_run", true.into()),
            ],
        ),
        (
            vec!["a", "--dry-run", "--verbose", "-v"],
            vec![("verbose", true.into()), ("dry_run", true.into())],
        ),
        (
            vec!["-n", "-3", "a", "-4"],
            vec![("limit", (-3).into()), ("second", (-4).into())],
        ),
        (vec!["a", "-r", "-.5"], vec![("ratio", (-0.5).into())]),
        (vec!["a", "-r1e3"], vec![("ratio", 1000.0.into())]),
        (
            vec!["a", "--limit", "9007199254740991"],
            vec![("limit", 9_007_199_254_740_991_i64.into())],
        ),
        (
            vec!["a", "+7", "b", "c"],
            vec![("second", 7.into()), ("rest", vec!["b", "c"].into())],
        ),
        (
            vec!["a", "1", "--", "-v", "--", "--help"],
            vec![
                ("second", 1.into()),
                ("rest", vec!["-v", "--", "--help"].into()),
            ],
        ),
        (vec!["--", "-a"], vec![("first", "-a".into())]),
        (vec!["-"], vec![("first", "-".into())]),
        (vec![""], vec![("first", "".into())]),
        (
            vec!["a", "-t", "x", "--tag=-y", "-tz=1", "--tag", ""],
            vec![("tag", vec!["x", "-y", "z=1", ""].into())],
        ),
        (vec!["a", "--tag", "-"], vec![("tag", vec!["-"].into())]),
        (
            vec!["a", "--level", "high", "--even", "4"],
            vec![("level", "high".into()), ("even", 4.into())],
        ),
    ] {
        let output = fino(dir.path(), &[&["tool.luau"], args.as_slice()].concat());
        assert!(output.status.success(), "{args:?}: {output:?}");
        let mut found: Value = serde_json::from_slice(&output.stdout).unwrap();
        // An empty Luau table is written as an object.
        for list in ["rest", "tag"] {
            if found[list] == serde_json::json!({}) {
                found[list] = serde_json::json!([]);
            }
        }
        let expected = values(&changes);
        for (name, value) in expected.as_object().unwrap() {
            let same = value.as_f64().is_some() && value.as_f64() == found[name].as_f64();
            assert!(same || *value == found[name], "{args:?}: {name}: {found}");
        }
        assert_eq!(
            found.as_object().unwrap().len(),
            expected.as_object().unwrap().len(),
            "{args:?}: {found}"
        );
    }
}

#[test]
fn a_wrong_command_line_exits_with_2_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tool.luau"), TOOL).unwrap();
    for (args, expected) in [
        (vec![], "FIRST is required"),
        (vec!["a", "--limt", "3"], "unknown option '--limt'"),
        (vec!["a", "--"], ""),
        (vec!["a", "-x"], "unknown option '-x'"),
        (vec!["a", "-vx"], "unknown option '-x' in '-vx'"),
        (vec!["a", "-3d"], "unknown option '-3' in '-3d'"),
        (vec!["a", "--="], "unknown option '--'"),
        (vec!["a", "b"], "SECOND: expected a whole number, got 'b'"),
        (vec!["a", "--limit"], "--limit needs a value"),
        (vec!["a", "-n"], "--limit needs a value"),
        (
            vec!["a", "--tag", "--verbose"],
            "--tag needs a value. Write --tag=--verbose if '--verbose' is the value",
        ),
        (vec!["a", "-n1", "-n2"], "--limit is given twice"),
        (vec!["a", "--verbose=true"], "--verbose takes no value"),
        (
            vec!["a", "--limit=1.5"],
            "--limit: expected a whole number, got '1.5'",
        ),
        (
            vec!["a", "--limit=0x10"],
            "--limit: expected a whole number, got '0x10'",
        ),
        (
            vec!["a", "--limit="],
            "--limit: expected a whole number, got ''",
        ),
        (
            vec!["a", "--limit", "9007199254740992"],
            "--limit: '9007199254740992' is too large. The limit is 9007199254740991",
        ),
        (
            vec!["a", "--ratio", "nan"],
            "--ratio: expected a number, got 'nan'",
        ),
        (
            vec!["a", "--ratio", "1e999"],
            "--ratio: expected a number, got '1e999'",
        ),
        (
            vec!["a", "--ratio= 1"],
            "--ratio: expected a number, got ' 1'",
        ),
        (
            vec!["a", "--level", "mid"],
            "--level: expected high, low, got 'mid'",
        ),
        (vec!["a", "--even", "3"], "--even: '3' is not even"),
    ] {
        let output = fino(dir.path(), &[&["tool.luau"], args.as_slice()].concat());
        if expected.is_empty() {
            assert!(output.status.success(), "{args:?}: {output:?}");
            continue;
        }
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let usage = "usage: tool [OPTIONS] FIRST [SECOND] [REST...]\ntry 'tool --help'\n";
        assert_eq!(
            text(&output.stderr),
            format!("tool: {expected}\n{usage}"),
            "{args:?}"
        );
    }
}

#[test]
fn the_environment_comes_after_the_command_line_and_before_the_default() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tool.luau"), TOOL).unwrap();
    for (variable, args, expected) in [
        ("high", vec!["a"], r#""level":"high""#),
        ("high", vec!["a", "--level=low"], r#""level":"low""#),
        ("mid", vec!["a", "--level=low"], r#""level":"low""#),
        (
            "mid",
            vec!["a"],
            "tool: --level from LEVEL: expected high, low, got 'mid'",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .env("LEVEL", variable)
            .arg("tool.luau")
            .args(&args)
            .output()
            .unwrap();
        let shown = text(&output.stdout) + &text(&output.stderr);
        assert!(shown.contains(expected), "{variable} {args:?}: {shown}");
    }
}

#[test]
fn help_and_version_go_to_stdout_with_status_0() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("remote.luau"),
        r#"local cli = require("@fino/cli")
local ctx, argv = ...
local add = cli.command({
    about = "Add a remote",
    arguments = {name = cli.string({}), url = cli.string({placeholder = "URL", help = "Where it is\nor will be"})},
    options = {
        token = cli.string({required = true, env = "TOKEN", help = "Access"}),
        mode = cli.choice({push = "Send only", fetch = "Receive only"}, {optional = true}),
        depth = cli.integer({short = "d", default = 1}),
        tag = cli.list(cli.string({required = true})),
    },
})
local args = cli.parse(ctx, argv, {
    name = "remote", version = "0.3.1", about = "Manage remotes.",
    arguments = {place = cli.string({})},
    commands = {
        list_all = cli.command({about = "Show them all"}),
        add = add,
        group = cli.command({commands = {add = add}}),
    },
})
print(args.place, args.command.name, args.command.args.command and args.command.args.command.name)
"#,
    )
    .unwrap();
    let root = "Manage remotes.

usage: remote PLACE COMMAND

Commands:
  add       Add a remote
  list-all  Show them all
  group

Arguments:
  PLACE

Options:
  -h, --help     Print this help
  -V, --version  Print the version
";
    let add = |path: &str| {
        format!(
            "Add a remote

usage: remote PLACE {path} [OPTIONS] --token TOKEN --tag TAG NAME URL

Arguments:
  NAME
  URL   Where it is
        or will be

Options:
      --token TOKEN  Access [required] [env: TOKEN]
      --mode MODE
                       fetch  Receive only
                       push   Send only
  -d, --depth DEPTH  [default: 1]
      --tag TAG      [required]
  -h, --help         Print this help
"
        )
    };
    for (args, expected) in [
        (vec!["--help"], root.to_owned()),
        (vec!["here", "-h"], root.to_owned()),
        (vec!["--version"], "remote 0.3.1\n".to_owned()),
        (vec!["-V"], "remote 0.3.1\n".to_owned()),
        (vec!["here", "add", "--help"], add("add")),
        // The errors below suggest this one.
        (vec!["here", "group", "add", "--help"], add("group add")),
        (vec!["here", "group", "add", "x", "-dh"], String::new()),
        (vec!["here", "group", "add", "x", "-h"], add("group add")),
        (vec!["here", "list-all"], "here\tlist_all\tnil\n".to_owned()),
        (
            vec!["here", "group", "add", "--token=1", "--tag=x", "a", "b"],
            "here\tgroup\tadd\n".to_owned(),
        ),
    ] {
        let output = fino(dir.path(), &[&["remote.luau"], args.as_slice()].concat());
        if expected.is_empty() {
            // `-dh` gives `-d` the value `h`.
            assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
            continue;
        }
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert_eq!(text(&output.stdout), expected, "{args:?}");
        assert_eq!(output.stderr, b"", "{args:?}");
    }
    for (args, expected) in [
        (
            vec!["here"],
            "remote: a command is required\nusage: remote PLACE COMMAND\ntry 'remote --help'\n",
        ),
        (
            vec!["here", "list_all"],
            "remote: unknown command 'list_all'\nusage: remote PLACE COMMAND\ntry 'remote --help'\n",
        ),
        (
            vec!["here", "group", "add", "a"],
            "remote: URL is required\nusage: remote PLACE group add [OPTIONS] --token TOKEN --tag TAG NAME URL\ntry 'remote here group add --help'\n",
        ),
        (
            vec!["here", "add", "--version"],
            "remote: unknown option '--version'\nusage: remote PLACE add [OPTIONS] --token TOKEN --tag TAG NAME URL\ntry 'remote here add --help'\n",
        ),
    ] {
        let output = fino(dir.path(), &[&["remote.luau"], args.as_slice()].concat());
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(text(&output.stderr), expected, "{args:?}");
    }
}

#[test]
fn a_mistake_in_a_description_raises_at_the_line_that_has_it() {
    let dir = tempfile::tempdir().unwrap();
    for (body, expected) in [
        ("cli.integer({defualt = 1})", format!("cli.integer: unknown setting 'defualt'. {SETTINGS}")),
        ("cli.string('x')", "cli.string: expected a table of settings, got string".to_owned()),
        ("cli.string({help = 1})", "cli.string: 'help' must be a string".to_owned()),
        ("cli.string({required = false})", "cli.string: 'required' must be true, or left out".to_owned()),
        ("cli.string({optional = true, default = ''})", "cli.string: 'default' and 'optional' exclude each other".to_owned()),
        ("cli.string({short = 'ab'})", "cli.string: 'short' must be one letter, got 'ab'".to_owned()),
        ("cli.flag({short = 'h'})", "cli.flag: 'short' cannot be 'h', which prints the help".to_owned()),
        ("cli.flag({env = 'A'})", "cli.flag: unknown setting 'env'. A flag accepts help and short.".to_owned()),
        ("cli.string({default = 1})", "cli.string: 'default' must be a string".to_owned()),
        ("cli.number({default = '1'})", "cli.number: 'default' must be a number".to_owned()),
        ("cli.integer({default = 1.5})", "cli.integer: 'default' must be a whole number".to_owned()),
        ("cli.choice({a = ''}, {default = 'b'})", "cli.choice: the default 'b' is not one of the choices".to_owned()),
        ("cli.choice({}, {})", "cli.choice: expected a table of choices, such as {json = \"One object per line\"}".to_owned()),
        ("cli.choice({'a'}, {})", "cli.choice: each choice is a name with a help text, such as {json = \"One object per line\"}".to_owned()),
        ("cli.custom('x', {})", "cli.custom: expected a function that reads the text, got string".to_owned()),
        ("cli.list(cli.flag({}))", "cli.list: expected one value, such as cli.string({})".to_owned()),
        ("cli.list(cli.string({env = 'A'}))", "cli.list: a list takes no 'env' setting".to_owned()),
        ("cli.command('x')", "cli.command: expected a table, got string".to_owned()),
        ("cli.parse(ctx, argv, {})", "cli.parse: expected a table with a 'name', which the help and the errors show".to_owned()),
        ("cli.parse(ctx, nil, {name = 't'})", "cli.parse: expected the array of arguments, got nil".to_owned()),
        ("cli.parse(argv, {name = 't'})", "cli.parse: the first argument has no 'env'.".to_owned()),
        ("try({nmae = 1})", "cli.try_parse: unknown field 'nmae'. Accepted fields: about, arguments, commands, options, name, version.".to_owned()),
        ("try({options = {a = 1}})", "cli.try_parse: 'a' must come from a function such as cli.string".to_owned()),
        ("try({options = {['a-b'] = cli.flag({})}})", "cli.try_parse: 'a-b' is not a name of letters, digits and underscores".to_owned()),
        ("try({options = {help = cli.flag({})}})", "cli.try_parse: 'help' cannot be declared, because --help prints it".to_owned()),
        ("try({version = '1', options = {version = cli.flag({})}})", "cli.try_parse: 'version' cannot be declared, because --version prints it".to_owned()),
        ("try({options = {a = cli.flag({short = 'x'}), b = cli.flag({short = 'x'})}})", "cli.try_parse: '-x' is declared twice".to_owned()),
        ("try({arguments = {a = cli.string({})}, options = {a = cli.string({})}})", "cli.try_parse: 'a' is declared twice".to_owned()),
        ("try({arguments = {a = cli.flag({})}})", "cli.try_parse: 'a' is a flag, which belongs in options".to_owned()),
        ("try({arguments = {a = cli.string({short = 'a'})}})", "cli.try_parse: 'a' is an argument, which has no 'short'".to_owned()),
        ("try({arguments = {a = cli.list(cli.string({})), b = cli.string({})}})", "cli.try_parse: 'a' takes all the arguments that are left, so 'b' cannot follow it".to_owned()),
        ("try({arguments = {a = cli.string({optional = true}), b = cli.string({})}})", "cli.try_parse: 'b' is required, so it cannot follow 'a', which can be left out".to_owned()),
        ("try({arguments = {a = cli.list(cli.string({}))}, commands = {b = cli.command({})}})", "cli.try_parse: 'a' comes before a command, so it must be one required value".to_owned()),
        ("try((function() local p = cli.string({}); return {arguments = {a = p, b = p}} end)())", "cli.try_parse: 'a' and 'b' are the same value, which has one place. Describe each with its own call".to_owned()),
        ("try({commands = {}})", "cli.try_parse: 'commands' is empty".to_owned()),
        ("try({commands = {a = {}}})", "cli.try_parse: command 'a' must come from cli.command".to_owned()),
        ("try({commands = {a = cli.command({commands = {b = cli.command({x = 1})}})}})", "cli.try_parse: a b: unknown field 'x'. Accepted fields: about, arguments, commands, options.".to_owned()),
    ] {
        let (body, line) = match body.strip_prefix("try(") {
            Some(rest) => (
                format!("local spec = {}\nspec.name = 't'\ncli.try_parse({{}}, spec)", rest.strip_suffix(')').unwrap()),
                5,
            ),
            None => (format!("local _ = {body}"), 3),
        };
        let source = format!("local cli: any = require(\"@fino/cli\")\nlocal ctx, argv = ...\n{body}\n");
        fs::write(dir.path().join("entry.luau"), source).unwrap();
        let output = fino(dir.path(), &["entry.luau"]);
        assert_eq!(output.status.code(), Some(1), "{body}: {output:?}");
        let expected = format!("entry.luau:{line}: {expected}");
        assert!(text(&output.stderr).contains(&expected), "{body}: {}", text(&output.stderr));
    }
}

#[test]
fn a_custom_reader_that_returns_nil_is_an_error_in_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let source = "local cli: any = require('@fino/cli')\nlocal ctx, argv = ...\ncli.parse(ctx, argv, {name = 't', arguments = {a = cli.custom(function() end, {})}})\n";
    fs::write(dir.path().join("entry.luau"), source).unwrap();
    let output = fino(dir.path(), &["entry.luau", "x"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        text(&output.stderr).contains("the function given to cli.custom returned nil"),
        "{output:?}"
    );
}

#[test]
fn a_task_and_a_built_app_read_the_same_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("tool.luau"), TOOL).unwrap();
    fs::write(
        path.join("fino.toml"),
        "version = 1\n[tasks.tool]\nfile = \"tool.luau\"\n",
    )
    .unwrap();
    let mut runs = vec![
        vec![
            env!("CARGO_BIN_EXE_fino").to_owned(),
            "tool.luau".to_owned(),
        ],
        [env!("CARGO_BIN_EXE_fino"), "tasks", "run", "tool"]
            .map(str::to_owned)
            .to_vec(),
    ];
    for (name, flags) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let app = path.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let app = app.to_str().unwrap();
        let output = fino(
            path,
            &[&["build"], flags, &["tool.luau", "-o", app]].concat(),
        );
        assert!(output.status.success(), "{output:?}");
        runs.push(vec![app.to_owned()]);
    }
    for args in [
        vec!["--help"],
        vec!["a", "2", "b", "-vn3"],
        vec!["-i", "4", "a"],
        vec!["a", "--limt"],
    ] {
        let outcomes: Vec<_> = runs
            .iter()
            .map(|run| {
                let output = Command::new(&run[0])
                    .current_dir(path)
                    .args(&run[1..])
                    .args(&args)
                    .output()
                    .unwrap();
                (
                    output.status.code(),
                    text(&output.stdout),
                    text(&output.stderr),
                )
            })
            .collect();
        for (run, outcome) in runs.iter().zip(&outcomes) {
            assert_eq!(*outcome, outcomes[0], "{run:?} {args:?}");
        }
        assert_eq!(
            outcomes[0].0,
            Some(if args.contains(&"--limt") { 2 } else { 0 }),
            "{args:?}: {outcomes:?}"
        );
    }
}

#[test]
fn a_rust_host_parses_again_after_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("replay.luau");
    fs::write(
        &path,
        r#"--!strict
local cli = require("@fino/cli")
local spec = {name = "replay", options = {limit = cli.integer({default = 10})}}
return {read = function(argv: {string})
    return cli.try_parse(argv, spec)
end}
"#,
    )
    .unwrap();
    let lua = fino::mlua::Lua::new();
    let module = fino::load_module(&lua, &path).unwrap();
    let parse: fino::mlua::Function = module.get("read").unwrap();
    let read = |argv: &[&str]| parse.call::<fino::mlua::Table>(argv.to_vec()).unwrap();
    let failed = read(&["--limit", "ten"]);
    assert_eq!(failed.get::<String>("kind").unwrap(), "error");
    assert_eq!(
        failed.get::<String>("message").unwrap(),
        "--limit: expected a whole number, got 'ten'\nusage: replay [OPTIONS]\ntry 'replay --help'"
    );
    let done = read(&["--limit", "5"]);
    assert_eq!(done.get::<String>("kind").unwrap(), "args");
    assert_eq!(
        done.get::<fino::mlua::Table>("args")
            .unwrap()
            .get::<i64>("limit")
            .unwrap(),
        5
    );
    assert_eq!(read(&["-h"]).get::<String>("kind").unwrap(), "help");
}
