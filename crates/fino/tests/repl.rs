use std::{
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
};

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

#[test]
fn the_luau_prompt_edits_the_live_row_and_keeps_session_globals() -> io::Result<()> {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total/main.luau");
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-i"])
        .arg(entry)
        .arg("coffee")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(
        br#"row = workspace
do
    workspace.quantity = 6
end
rawequal(row, refresh(workspace))
workspace.total
bump = function(n)
    return n + 1
end
bump(workspace.total)
--[=[
a multiline comment
]=]
s = [[
line one
line two]]
s
:inspect workspace
  :help
:help refresh
:source refresh
"#,
    )?;
    let output = child.wait_with_output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let transcript = lf(&output.stdout);
    let transcript = String::from_utf8_lossy(&transcript);
    assert!(
        transcript.starts_with("coffee 18.00\ntrue\n27\n28\n"),
        "{transcript}"
    );
    assert!(
        transcript.contains(r#""line one\nline two""#),
        "{transcript}"
    );
    assert!(transcript.contains("quantity = 6"), "{transcript}");
    for usage in [":help EXPR", ":source EXPR", ":inspect EXPR", "Ctrl-D"] {
        assert!(transcript.contains(usage), "{transcript}");
    }
    assert!(transcript.contains("refresh (1 parameter)"), "{transcript}");
    assert!(
        transcript.contains("local function refresh(row: rows.Row): rows.Row"),
        "{transcript}"
    );
    assert!(
        transcript.contains("return rows.discount(10, row)"),
        "{transcript}"
    );
    Ok(())
}

#[test]
fn separately_loaded_inline_chunks_keep_their_source_in_one_vm() -> fino::mlua::Result<()> {
    use fino::{
        InlineLanguage, Repl, ReplInput,
        mlua::{Function, Lua, Value},
    };

    let lua = Lua::new();
    let first = "return function() return 1 end";
    let second = "return function() return 2 end";
    let exports = lua.create_table()?;
    for (name, source) in [("first", first), ("second", second)] {
        let chunk = fino::load_inline(&lua, InlineLanguage::Luau, source)?;
        exports.raw_set(name, chunk.call::<Function>(())?)?;
    }
    let mut repl = Repl::in_environment(
        &lua,
        lua.globals(),
        exports,
        Value::Nil,
        lua.create_table()?,
        lua.create_table()?,
    )?;
    for (name, source) in [("first", first), ("second", second)] {
        let ReplInput::Display(output) = repl.eval(&format!(":source {name}"))? else {
            panic!("expected the original source for {name}");
        };
        assert_eq!(output, format!("<eval>.luau:1\n{source}"));
    }
    Ok(())
}

#[test]
fn completion_reads_live_bindings_and_table_fallbacks_in_lookup_order() -> fino::mlua::Result<()> {
    use fino::{
        Repl,
        mlua::{Lua, Value},
    };

    let lua = Lua::new();
    let exports = lua.create_table()?;
    let parent = lua.create_table()?;
    let fallback = lua.create_table()?;
    exports.raw_set("probeExport", true)?;
    exports.raw_set("probeShared", lua.create_table_from([("exported", true)])?)?;
    parent.raw_set("probeShared", false)?;
    fallback.raw_set("probeInherited", true)?;
    fallback.raw_set("probe-invalid", true)?;
    parent.set_metatable(Some(lua.create_table_from([("__index", &fallback)])?))?;
    fallback.set_metatable(Some(lua.create_table_from([("__index", &parent)])?))?;
    let mut repl = Repl::in_environment(
        &lua,
        parent,
        exports,
        Value::Nil,
        lua.create_table()?,
        lua.create_table()?,
    )?;
    repl.eval("probeGlobal = 37; probeShared = {own = true}")?;
    let (start, names) = repl.complete("probe", 5)?;
    assert_eq!(start, 0);
    assert_eq!(
        names,
        [
            "probeExport",
            "probeGlobal",
            "probeInherited",
            "probeShared"
        ]
    );
    assert_eq!(repl.complete("probeShared.", 12)?.1, ["probeShared.own"]);
    repl.eval("probeGlobal = nil; probeShared = nil")?;
    assert!(repl.complete("probeG", 6)?.1.is_empty());
    assert_eq!(
        repl.complete("probeShared.", 12)?.1,
        ["probeShared.exported"]
    );

    let text = "print('é', probe)";
    let cursor = text.find(')').unwrap();
    let (start, names) = repl.complete(text, cursor)?;
    assert_eq!(&text[start..cursor], "probe");
    assert_eq!(names, ["probeExport", "probeInherited", "probeShared"]);
    assert!(repl.complete("probeExport", 5)?.1.is_empty());
    repl.eval("formatPrice = 19")?;
    assert_eq!(repl.complete("for", 3)?.1, ["formatPrice"]);
    for fragment in [
        "-- probe",
        "'probe",
        "[[probe",
        "obj:probe",
        "obj. probe",
        "",
    ] {
        assert!(
            repl.complete(fragment, fragment.len())?.1.is_empty(),
            "{fragment}"
        );
    }

    let getter = lua.create_function(|_, ()| -> fino::mlua::Result<()> {
        panic!("completion invoked the host's __index")
    })?;
    fallback.set_metatable(Some(lua.create_table_from([("__index", getter)])?))?;
    assert_eq!(repl.complete("probeI", 6)?.1, ["probeInherited"]);
    Ok(())
}

#[test]
fn prompt_renders_table_fields_and_preserves_sparse_indices() -> io::Result<()> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-i", "-e", "return nil"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let forms = r#"
return {}, {}, 3
{[4] = "gap", false, [0] = 0, [1.5] = false, ["bad-key"] = 5, ["end"] = true, a = 3}
{"naïve", ["café"] = "it's tea"}
{[string.char(255)] = string.char(0, 49, 10, 34, 92, 128)}
numbers = {}; for i = 16, 1, -1 do numbers[i] = i end
numbers
numbers[17] = 17
numbers
trap = function() error("unexpected metamethod") end
cycle = setmetatable({}, {__iter = trap, __tostring = trap, __len = trap, __index = trap}); cycle.self = cycle
{cycle, [cycle] = trap}
cycle
6 * 7
"#;
    child.stdin.take().unwrap().write_all(forms.as_bytes())?;
    let output = child.wait_with_output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = [
        "{}\t{}\t3",
        r#"{false, [4] = "gap", ["bad-key"] = 5, ["end"] = true, [0] = 0, [1.5] = false, a = 3}"#,
        r#"{"naïve", ["café"] = "it's tea"}"#,
        r#"{["\xff"] = "\x001\n\"\\\x80"}"#,
        "{1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16}",
        "{…}",
        "{{…}, [{…}] = #<function>}",
        "{self = {…}}",
        "42",
    ];
    assert_eq!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .collect::<Vec<_>>(),
        expected
    );
    Ok(())
}
