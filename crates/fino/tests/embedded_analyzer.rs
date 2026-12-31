use std::{fs, process::Command};

#[test]
fn checks_imports_and_reports_authored_diagnostics_without_an_analyzer_on_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let empty_path = path.join("empty-path");
    fs::create_dir(&empty_path).unwrap();
    fs::write(
        path.join("entry.luau"),
        "--!strict\nlocal score = require('./score.luau')\nreturn score.run(42)\n",
    )
    .unwrap();
    fs::write(
        path.join("score.luau"),
        "return {run = function(n: number) return n + 1 end}",
    )
    .unwrap();

    let check = || {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(path)
            .env("PATH", &empty_path)
            .args(["check", "entry.luau"])
            .output()
            .unwrap()
    };

    let passed = check();
    assert!(passed.status.success(), "{passed:?}");
    assert!(
        passed.stdout.is_empty() && passed.stderr.is_empty(),
        "{passed:?}"
    );

    fs::write(
        path.join("entry.luau"),
        "--!strict\nlocal score = require('./score.luau')\nreturn score.run(\"one\")\n",
    )
    .unwrap();
    let failed = check();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    let error = String::from_utf8_lossy(&failed.stderr);
    assert!(error.contains("entry.luau:3:18: TypeError:"), "{error}");
    assert!(
        error.contains("return score.run(\"one\")\n                 ^"),
        "{error}"
    );
}

#[test]
fn analysis_parser_flags_are_independent_of_the_runtime_parser() {
    let lua = fino::mlua::Lua::new();
    let source = "--!strict\nif local value = 3 then return value end";
    assert!(lua.load(source).into_function().is_err());
    fino::check_inline(fino::InlineLanguage::Luau, source).unwrap();
    assert!(lua.load(source).into_function().is_err());
}

#[test]
fn a_check_does_not_depend_on_the_stack_of_its_caller() {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cookbook/link-check.luau");
    let source = fs::read_to_string(&script).unwrap();
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || {
            let namespaces = fino::Namespaces::default;
            let saved = fino::check_file_report(&script, namespaces());
            assert!(saved.ok, "{saved}");
            let inline = fino::InlineLanguage::Luau;
            let report = fino::check_inline_report(inline, &source, namespaces());
            assert!(report.ok, "{report}");
            let broken = format!("{source}\nlocal wrong: number = \"text\"\n");
            let report = fino::check_inline_report(inline, &broken, namespaces());
            assert!(!report.ok);
            assert_eq!(report.diagnostics[0].code, "TypeError");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn embedded_check_preserves_warnings_modes_and_type_functions() {
    let dir = tempfile::tempdir().unwrap();
    let check = |source: &str| {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .env("PATH", dir.path())
            .args(["check", "--lang", "luau", "-e", source])
            .output()
            .unwrap()
    };

    let lint = check("--!strict\nlocal unused = true\nreturn 1");
    assert!(lint.status.success() && lint.stdout.is_empty(), "{lint:?}");
    assert!(
        String::from_utf8_lossy(&lint.stderr).contains("<eval>.luau:2:7: LocalUnused:"),
        "{lint:?}"
    );

    let syntax = check("--!strict\nexport local answer = 42\nreturn answer");
    assert_eq!(syntax.status.code(), Some(1), "{syntax:?}");
    assert!(
        String::from_utf8_lossy(&syntax.stderr).contains(
            "<eval>.luau:3:1: SyntaxError: Exporting values is not compatible with top-level return"
        ),
        "{syntax:?}"
    );

    for source in [
        "--!nocheck\nlocal value: number = \"no\"\nreturn value",
        "--!strict\ntype function make() return types.singleton(\"ok\") end\nlocal value: make<> = \"ok\"\nreturn value",
    ] {
        let passed = check(source);
        assert!(
            passed.status.success() && passed.stdout.is_empty() && passed.stderr.is_empty(),
            "{passed:?}"
        );
    }
}
