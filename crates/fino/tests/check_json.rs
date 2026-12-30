use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn check(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn report(output: Output, status: i32) -> Value {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn json_and_text_share_authored_locations_after_shebang_unicode_and_import_rewriting() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("long-helper-name.luau"),
        "--!strict\nreturn { accept = function(n: number) return n end }\n",
    )
    .unwrap();
    let line = r#"local helper = require("./long-helper-name.luau"); local label = "é"; return helper.accept(label)"#;
    fs::write(
        root.join("main.luau"),
        format!("#!/usr/bin/env fino\n--!strict\n{line}\n"),
    )
    .unwrap();
    fs::write(
        root.join("imports-main.luau"),
        "return require('./child.luau')\n",
    )
    .unwrap();
    fs::write(root.join("child.luau"), format!("--!strict\n{line}\n")).unwrap();
    let column = line[..line.rfind("label").unwrap()].chars().count() + 1;
    for (entry, subject, line_number) in [
        ("main.luau", "main.luau", 3),
        ("imports-main.luau", "child.luau", 2),
    ] {
        let readable = check(root, &["check", entry]);
        assert_eq!(readable.status.code(), Some(1));
        let text = String::from_utf8(readable.stderr).unwrap();
        let payload = report(check(root, &["check", "--json", entry]), 1);
        assert_eq!(payload["ok"], false);
        let error = payload["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["code"] == "TypeError")
            .unwrap();
        let path = error["path"].as_str().unwrap();
        assert!(Path::new(path).ends_with(subject), "{error}");
        assert_eq!(error["severity"], "error");
        assert_eq!(
            error["range"],
            json!({
                "start": {"line":line_number, "column":column},
                "end": {"line":line_number, "column":column + "label".len()},
            })
        );
        assert!(
            text.contains(&format!(
                "{path}:{line_number}:{column}: TypeError: {}",
                error["message"].as_str().unwrap()
            )),
            "{text}"
        );
        assert!(text.contains(line), "{text}");
    }
}

#[test]
fn inline_checks_distinguish_warnings_from_failure_and_have_a_silent_rust_api() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = "--!strict\nlocal unused = 1\nreturn 2";
    let warning = report(
        check(root, &["check", "--json", "--lang", "luau", "-e", source]),
        0,
    );
    assert_eq!(warning["ok"], true);
    let lint = &warning["diagnostics"][0];
    assert_eq!(lint["severity"], "warning");
    assert_eq!(lint["code"], "LocalUnused");
    assert_eq!(lint["path"], "<eval>.luau");
    assert_eq!(lint["range"]["start"], json!({"line":2,"column":7}));
    let text = check(root, &["check", "-e", source]);
    assert_eq!(text.status.code(), Some(0));
    assert!(text.stdout.is_empty());
    let text = String::from_utf8(text.stderr).unwrap();
    assert!(text.contains("<eval>.luau:2:7: LocalUnused"), "{text}");
    let embedded =
        fino::check_inline_report(fino::InlineLanguage::Luau, source, Default::default());
    assert_eq!(serde_json::to_value(embedded).unwrap(), warning);

    let clean = report(check(root, &["check", "--json", "-e", "return 2"]), 0);
    assert_eq!(clean, json!({"ok":true, "diagnostics":[]}));
    let syntax = report(
        check(
            root,
            &[
                "check",
                "--json",
                "-e",
                "export local answer = 42\nreturn answer",
            ],
        ),
        1,
    );
    assert_eq!(syntax["diagnostics"][0]["code"], "SyntaxError");
    assert_eq!(syntax["diagnostics"][0]["severity"], "error");
}

#[test]
fn graph_failures_use_the_same_report_envelope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = "return require(\"./missing\")\n";
    fs::write(root.join("main.luau"), source).unwrap();
    let payload = report(check(root, &["check", "--json", "main.luau"]), 1);
    assert_eq!(payload["ok"], false);
    let missing_import = &payload["diagnostics"][0];
    assert_eq!(missing_import["severity"], "error");
    assert_eq!(missing_import["code"], "ImportError");
    assert_eq!(missing_import["path"], "main.luau");
    assert_eq!(
        missing_import["range"],
        json!({
            "start": {"line":1, "column":16},
            "end": {"line":1, "column":27},
        })
    );

    let payload = report(check(root, &["check", "--json", "absent.luau"]), 1);
    let missing_entry = &payload["diagnostics"][0];
    assert_eq!(missing_entry["code"], "SourceError");
    assert_eq!(missing_entry["path"], "absent.luau");
    assert!(missing_entry.get("range").is_none());
}

#[test]
fn import_cycle_chains_use_canonical_paths_for_relative_and_absolute_entries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();
    let entry = root.join("same.luau");
    let child = sub.join("same.luau");
    fs::write(&entry, "--!strict\nreturn require('./sub/same')\n").unwrap();
    fs::write(&child, "--!strict\nreturn require('../same')\n").unwrap();

    let entry_id = entry.canonicalize().unwrap();
    let child_id = child.canonicalize().unwrap();
    let alias = sub.join("../same.luau");
    for input in [Path::new("same.luau"), &entry, &alias] {
        // Cycle order and the diagnostic path still use the supplied entry spelling.
        let (path, first, second) = if input < child_id.as_path() {
            (input, entry_id.display(), child_id.display())
        } else {
            (child_id.as_path(), child_id.display(), entry_id.display())
        };
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(root)
            .args(["check", "--json"])
            .arg(input)
            .output()
            .unwrap();
        let payload = report(output, 1);
        assert_eq!(
            payload,
            json!({
                "ok": false,
                "diagnostics": [{
                    "severity": "error",
                    "code": "ImportCycle",
                    "path": path.display().to_string(),
                    "message": format!("cyclic import: {first} -> {second} -> {first}")
                }]
            })
        );
    }
}

#[test]
fn unknown_standard_imports_point_to_the_authored_literal_in_every_mode() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // The decoded path identifies the module. The range includes the quotes
    // and escape sequence as written, and counts é as one column.
    let prefix = "local _label = \"é\"; return require(";
    let column = prefix.chars().count() + 1;
    for (literal, spec) in [
        (r#""@fino/\x6eope""#, "@fino/nope"),
        (r#""@fino/nope\0tail""#, "@fino/nope\0tail"),
        ("'@lune/net'", "@lune/net"),
    ] {
        for mode in ["", "--!strict\n", "--!nonstrict\n", "--!nocheck\n"] {
            fs::write(root.join("probe.luau"), format!("{mode}{prefix}{literal})")).unwrap();
            let payload = report(check(root, &["check", "--json", "probe.luau"]), 1);
            let line = if mode.is_empty() { 1 } else { 2 };
            assert_eq!(
                payload,
                json!({
                    "ok": false,
                    "diagnostics": [{
                        "code": "ImportError", "severity": "error", "path": "probe.luau",
                        "message": format!("unknown standard module {spec:?}"),
                        "range": {
                            "start": {"line": line, "column": column},
                            "end": {"line": line, "column": column + literal.len()}
                        }
                    }]
                })
            );
        }
        let inline = format!("return require({literal})");
        for args in [&["probe.luau"][..], &["-e", &inline]] {
            let out = check(root, args);
            assert_eq!(out.status.code(), Some(1));
            let error = String::from_utf8(out.stderr).unwrap();
            assert_eq!(
                error.lines().next(),
                Some(format!("unknown standard module {spec:?} in Fino's registry").as_str())
            );
        }
    }
}

#[test]
fn grouped_literals_resolve_with_the_same_lexical_require_rules_as_relative_imports() {
    let check = |source: &str| {
        fino::check_inline_report(
            fino::InlineLanguage::Luau,
            &format!("--!nocheck\n{source}"),
            Default::default(),
        )
    };
    let report = check("return require((('@lune/net')))");
    assert!(!report.ok);
    let error = &report.diagnostics[0];
    assert_eq!(error.message, "unknown standard module \"@lune/net\"");
    let range = error.range.as_ref().unwrap();
    assert_eq!(
        (range.start.line, range.start.column, range.end.column),
        (2, 18, 29)
    );

    for path in ["@fino/nope", "./missing"] {
        let report = check(&format!(
            "local function install() require = tostring end\nreturn require({path:?})"
        ));
        assert!(!report.ok);
        assert_eq!(report.diagnostics[0].code, "ImportError");
        assert_eq!(report.diagnostics[0].range.as_ref().unwrap().start.line, 3);
        let local = check(&format!(
            "local require = tostring\nreturn require({path:?})"
        ));
        assert!(local.ok, "{local}");
    }
}

#[test]
fn non_utf8_module_paths_are_reported_at_the_literal() {
    for prefix in ["@fino/", "@lune/", "./"] {
        let literal = format!(r#""{prefix}\xFF""#);
        for mode in ["", "--!strict\n", "--!nonstrict\n", "--!nocheck\n"] {
            let report = fino::check_inline_report(
                fino::InlineLanguage::Luau,
                &format!("{mode}return require({literal})"),
                Default::default(),
            );
            assert!(!report.ok);
            let error = &report.diagnostics[0];
            assert_eq!(error.code, "ImportError");
            assert_eq!(error.message, "module path must be valid UTF-8");
            let span = error.range.as_ref().unwrap();
            assert_eq!(span.start.line, if mode.is_empty() { 1 } else { 2 });
            assert_eq!(
                (span.start.column, span.end.column),
                (16, 16 + literal.len())
            );
        }
    }
}

#[test]
fn malformed_luau_escapes_keep_their_native_syntax_diagnostic() {
    let report = fino::check_inline_report(
        fino::InlineLanguage::Luau,
        r#"return require("./\xZ4")"#,
        Default::default(),
    );
    assert!(!report.ok);
    assert_eq!(report.diagnostics[0].code, "SyntaxError");
    assert!(report.diagnostics[0].message.contains("malformed escape"));
}

#[test]
fn mixed_syntax_and_import_errors_follow_the_same_priority_for_both_path_families() {
    let first_diagnostic = |path: &str| {
        let source = format!(
            r#"require("./\xZ4")
require("{path}")"#
        );
        let report =
            fino::check_inline_report(fino::InlineLanguage::Luau, &source, Default::default());
        assert!(!report.ok);
        let diagnostic = report.diagnostics.into_iter().next().unwrap();
        (diagnostic.code, diagnostic.range.unwrap().start.line)
    };
    let relative = first_diagnostic("./missing");
    for standard in ["@fino/nope", "@lune/net"] {
        assert_eq!(first_diagnostic(standard), relative);
    }
}

#[test]
fn invalid_path_bytes_preserve_import_error_order() {
    for (first, second, message) in [
        (
            "./missing",
            r"@fino/\xFF",
            r#"module "./missing" not found"#,
        ),
        (
            r"@fino/\xFF",
            "./missing",
            "module path must be valid UTF-8",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            format!("require(\"{first}\")\nrequire(\"{second}\")"),
        )
        .unwrap();
        let payload = report(check(dir.path(), &["check", "--json", "main.luau"]), 1);
        let diagnostic = &payload["diagnostics"][0];
        assert_eq!(diagnostic["message"], message);
        assert_eq!(diagnostic["range"]["start"]["line"], 1);
        assert_bundle_error(dir.path(), &format!("main.luau:1:9: {message}"));
    }
}

#[test]
fn bundles_report_unsupported_calls_and_invalid_paths_in_source_order() {
    let invalid = r#"require("./\xFF")"#;
    let dynamic = "require(name)";
    let dir = tempfile::tempdir().unwrap();
    for (first, second, expected) in [
        (
            invalid,
            dynamic,
            "main.luau:1:9: module path must be valid UTF-8",
        ),
        (
            dynamic,
            invalid,
            "main.luau:1:1: bundled require expects one literal",
        ),
    ] {
        fs::write(dir.path().join("main.luau"), format!("{first}\n{second}")).unwrap();
        assert_bundle_error(dir.path(), expected);
    }
}

fn assert_bundle_error(root: &Path, expected: &str) {
    for args in [
        &["build", "main.luau", "-o", "app"][..],
        &["build", "--bytecode", "main.luau", "-o", "app"],
    ] {
        let output = check(root, args);
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn parser_recovery_reports_the_syntax_error_and_the_real_unused_local() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let fixture = "local x = 1\nlocal = 2\n";

    for (mode, syntax_line) in [("", 2), ("--!strict\n", 3), ("--!nonstrict\n", 3)] {
        fs::write(root.join("recovery.luau"), format!("{mode}{fixture}")).unwrap();
        let payload = report(check(root, &["check", "--json", "recovery.luau"]), 1);
        assert_eq!(payload["ok"], false);
        let diagnostics = payload["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 2, "{payload}");
        let syntax = &diagnostics[0];
        assert_eq!(syntax["code"], "SyntaxError");
        assert_eq!(syntax["severity"], "error");
        assert_eq!(
            syntax["message"],
            "Expected identifier when parsing variable name, got '='"
        );
        assert_eq!(
            syntax["range"]["start"],
            json!({"line": syntax_line, "column": 7})
        );
        let lint = &diagnostics[1];
        assert_eq!(lint["code"], "LocalUnused");
        assert_eq!(lint["severity"], "warning");
        assert_eq!(
            lint["message"],
            "Variable 'x' is never used; prefix with '_' to silence"
        );
    }

    fs::write(root.join("recovery.luau"), fixture).unwrap();
    let text = check(root, &["check", "recovery.luau"]);
    assert_eq!(text.status.code(), Some(1));
    assert!(text.stdout.is_empty());
    let text = String::from_utf8(text.stderr).unwrap();
    assert!(text.contains("recovery.luau:2:7: SyntaxError:"), "{text}");
    assert!(text.contains("recovery.luau:1:7: LocalUnused:"), "{text}");
    assert!(!text.contains("%error-id%"), "{text}");
}

#[test]
fn multiple_recovery_names_do_not_hide_legal_names_or_string_keys() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let prefix = r#"--!strict
local error_id = 1
local t = {["%error-id%"] = 1, ["%error-id%"] = 2}
"#;
    let recovered = format!(
        "{prefix}local , = 1, 2\nlocal function () end\nlocal methods = {{}}\nfunction methods.() end\nfunction methods.() end\nreturn t, methods\n"
    );
    let valid = format!("{prefix}return t\n");

    let payload = report(check(root, &["check", "--json", "-e", &recovered]), 1);
    assert_eq!(payload["ok"], false);
    let diagnostics = payload["diagnostics"].as_array().unwrap();
    let (syntax, lints) = diagnostics.split_at(5);
    let locations: Vec<_> = syntax
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic["severity"], "error");
            assert_eq!(diagnostic["code"], "SyntaxError");
            diagnostic["range"]["start"].clone()
        })
        .collect();
    assert_eq!(
        locations,
        [
            json!({"line":4, "column":7}),
            json!({"line":4, "column":9}),
            json!({"line":5, "column":16}),
            json!({"line":7, "column":18}),
            json!({"line":8, "column":18}),
        ]
    );
    assert_eq!(lints.len(), 2, "{payload}");
    assert_eq!(lints[0]["code"], "LocalUnused");
    assert_eq!(
        lints[0]["message"],
        "Variable 'error_id' is never used; prefix with '_' to silence"
    );
    assert_eq!(lints[1]["code"], "TableLiteral");
    assert_eq!(
        lints[1]["message"],
        "Table field '%error-id%' is a duplicate; previously defined at line 3"
    );
    let payload = report(check(root, &["check", "--json", "-e", &valid]), 0);
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["diagnostics"], json!(lints));
}

#[test]
fn only_real_function_names_get_named_return_lints_during_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = r#"--!nonstrict
local function real() if math.random() > 0.5 then return 1 end end
local function () g = 1; print(g); if math.random() > 0.5 then return 1 end end
return real
"#;
    let payload = report(check(root, &["check", "--json", "-e", source]), 1);
    let diagnostics = payload["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 3, "{payload}");
    assert_eq!(diagnostics[0]["code"], "SyntaxError");
    assert_eq!(
        diagnostics[0]["range"]["start"],
        json!({"line":3, "column":16})
    );
    let lint = &diagnostics[1];
    assert_eq!(lint["code"], "ImplicitReturn");
    assert_eq!(lint["severity"], "warning");
    assert!(
        lint["message"]
            .as_str()
            .unwrap()
            .starts_with("Function 'real' can implicitly return no values"),
        "{lint}"
    );
    let global = &diagnostics[2];
    assert_eq!(global["code"], "GlobalUsedAsLocal");
    assert_eq!(global["severity"], "warning");
    assert!(
        global["message"]
            .as_str()
            .unwrap()
            .starts_with("Global 'g' "),
        "{global}"
    );
}

#[test]
fn typed_options_work_with_generic_return_packs() {
    let temp = tempfile::tempdir().unwrap();
    let source = r#"--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

type Options = {read a: number?, read b: number?}
local function generic<R...>(use: () -> (R...), _options: Options?): (R...)
    return use()
end
local function plain(use: () -> (), _options: Options?)
    use()
end
local function values(): (number, string, boolean)
    return 7, "kept", true
end

plain(function() end, {a = 1})
generic(values, {a = 1, b = 2})
generic(values)

local empty: Options = {}
local partial: Options = {a = 1}
local complete: Options = {a = 1, b = 2}
local frozen: Options = {b = 2}
table.freeze(frozen)

generic(values, empty)
generic(values, complete)
generic(values, frozen)
local n: number, s: string, ok: boolean = generic(values, partial)

local sqlite_options: sqlite.OpenOptions = {busy_timeout = 0}
local write_version: number, write_label: string = sqlite.with_open(ctx, "options.db", function(db)
    return db:user_version(), "writer"
end, sqlite_options)
local read_version: number, read_label: string = sqlite.with_read_only(ctx, "options.db", function(db)
    return db:user_version(), "reader"
end, sqlite_options)
print(n, s, ok, write_version, write_label, read_version, read_label)
"#;
    let payload = report(check(temp.path(), &["check", "--json", "-e", source]), 0);
    assert_eq!(payload, json!({"ok": true, "diagnostics": []}));
}

#[test]
fn typed_options_and_generic_return_values_are_still_checked() {
    let temp = tempfile::tempdir().unwrap();
    let source = r#"--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

type RequiredOptions = {read a: number, read b: number?}
local function generic<R...>(use: () -> (R...), _options: RequiredOptions?): (R...)
    return use()
end

local wrong_name: sqlite.OpenOptions = {busy_timeot = 0}
local wrong_value: sqlite.OpenOptions = {busy_timeout = 0, synchronous = "off"}
local missing_required: RequiredOptions = {b = 2}
local n: number, wrong_result: number = generic(function() return 1, "value" end, missing_required)
local version: number, wrong_label: number = sqlite.with_read_only(ctx, "options.db", function(db)
    return db:user_version(), "reader"
end, wrong_name)
print(wrong_value, n, wrong_result, version, wrong_label)
"#;
    let payload = report(check(temp.path(), &["check", "--json", "-e", source]), 1);
    assert_eq!(payload["ok"], false);
    let diagnostics = payload["diagnostics"].as_array().unwrap();
    let expected = [
        ("{busy_timeot = 0}", "Unknown option 'busy_timeot'"),
        ("synchronous = \"off\"", "but got '\"off\"'"),
        ("RequiredOptions = {b = 2}", "missing field 'a'"),
        (
            "wrong_result: number",
            "Expected this to be 'number', but got 'string'",
        ),
        (
            "wrong_label: number",
            "Expected this to be 'number', but got 'string'",
        ),
    ];
    assert_eq!(diagnostics.len(), expected.len(), "{payload}");
    for (source_fragment, message_fragment) in expected {
        let line = source
            .lines()
            .position(|line| line.contains(source_fragment))
            .unwrap()
            + 1;
        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic["severity"] == "error"
                    && diagnostic["code"] == "TypeError"
                    && diagnostic["range"]["start"]["line"] == line
                    && diagnostic["message"]
                        .as_str()
                        .unwrap()
                        .contains(message_fragment)
            }),
            "{source_fragment}: {payload}"
        );
    }
}
