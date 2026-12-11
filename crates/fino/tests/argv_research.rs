use fino::mlua::{self, Function, Lua, Table};
use std::{cell::RefCell, path::Path, rc::Rc};

#[test]
fn one_host_controls_argument_results_output_and_recovery() -> mlua::Result<()> {
    let lua = Lua::new();
    lua.globals().set(
        "print",
        lua.create_function(|_, _: mlua::MultiValue| {
            Err::<(), _>(mlua::Error::runtime("unexpected ambient output"))
        })?,
    )?;
    let io = lua.create_table()?;
    let transcript = Rc::new(RefCell::new(Vec::new()));
    for stream in ["write-line", "write-error-line"] {
        let captured = transcript.clone();
        io.set(
            stream,
            lua.create_function(move |_, text: String| {
                captured.borrow_mut().push((stream, text));
                Ok(())
            })?,
        )?;
    }
    let ctx = lua.create_table_from([("io", io)])?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/argv/cli.luau");
    let fino::Entry::Script(entry) = fino::load_entry(&lua, &path)? else {
        panic!("expected a script");
    };
    let parse = |tokens: &[&str]| -> mlua::Result<Table> {
        entry.call((&ctx, lua.create_sequence_from(tokens.iter().copied())?))
    };
    let file = parse(&["file-summary", "src", "-r", "--format", "csv"])?;
    assert_eq!(file.get::<String>("directory")?, "src");
    assert!(file.get::<bool>("recursive")?);
    assert_eq!(file.get::<String>("format")?, "csv");
    assert_eq!(
        parse(&["file-summary", "--help"])?.get::<String>("kind")?,
        "help"
    );
    for invalid in [
        &["file-summary", "src", "--format", "xml"][..],
        &["journal", "replay", "review.db", "--limit", "bad"][..],
    ] {
        let result = parse(invalid)?;
        assert_eq!(result.get::<String>("kind")?, "error");
        assert!(!result.contains_key("limit")?);
    }
    let replay = parse(&["journal", "replay", "review.db", "--limit", "5"])?;
    assert_eq!(replay.get::<usize>("limit")?, 5);
    assert_eq!(replay.get::<String>("database")?, "review.db");
    let transcript = transcript.borrow();
    assert_eq!(
        transcript
            .iter()
            .map(|(stream, _)| *stream)
            .collect::<Vec<_>>(),
        [
            "write-line",
            "write-line",
            "write-error-line",
            "write-error-line",
            "write-line"
        ]
    );
    assert_eq!(transcript[4].1, "review.db 5");
    // The parser module itself needs no host or output capability.
    let module = fino::load_module(&lua, &path.with_file_name("commands.luau"))?;
    let pure: Function = module.get("parse")?;
    let result: Table =
        pure.call(lua.create_sequence_from(["journal", "replay", "review.db"])?)?;
    assert_eq!(result.get::<usize>("limit")?, 10);
    Ok(())
}

#[test]
fn upstream_help_and_bad_input_return_to_the_same_embedding_host() -> mlua::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    std::fs::copy(
        root.join("vendor/argparse/argparse.lua"),
        dir.join("luarocks.luau"),
    )?;
    let wrapper = std::fs::read_to_string(root.join("lua/fino/cli.lua"))?;
    std::fs::write(
        dir.join("earlier-wrapper.luau"),
        wrapper.replace("require(\"fino._argparse\")", "require(\"./luarocks\")"),
    )?;
    std::fs::copy(
        root.join("research/argv/legacy-examples.lua"),
        dir.join("examples.luau"),
    )?;
    std::fs::write(
        dir.join("entry.luau"),
        r#"-- fino: script
        local implementation, program, argv = ...
        return require("./examples")(require("./luarocks"), require("./earlier-wrapper"), implementation, program, argv)
    "#,
    )?;
    let lua = Lua::new();
    lua.globals().set(
        "print",
        lua.create_function(|_, _: mlua::MultiValue| {
            Err::<(), _>(mlua::Error::runtime("parser printed to the host"))
        })?,
    )?;
    let fino::Entry::Script(entry) = fino::load_entry(&lua, &dir.join("entry.luau"))? else {
        panic!("expected script");
    };
    for implementation in ["builder", "wrapper"] {
        let parse = |program: &str, argv: &[&str]| -> mlua::Result<String> {
            entry.call((
                implementation,
                program,
                lua.create_sequence_from(argv.iter().copied())?,
            ))
        };
        assert_eq!(
            parse("file-summary", &["src", "-r", "--format", "csv"])?,
            "src true csv"
        );
        assert!(parse("file-summary", &["--help"])?.contains("Usage: file-summary"));
        assert!(parse("file-summary", &["src", "--format", "xml"])?.starts_with("error:"));
        assert!(
            parse("journal", &["replay", "review.db", "--limit", "bogus"])?.starts_with("error:")
        );
        assert_eq!(
            parse("journal", &["replay", "review.db", "--limit", "5"])?,
            "review.db 5"
        );
    }
    Ok(())
}
