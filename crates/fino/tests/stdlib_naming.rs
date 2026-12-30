use std::fs;
use std::path::Path;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

/// Public names in the standard library use snake_case. A hyphenated key needs
/// index syntax in Luau, so no `@fino/*` module may define one. The `lune-*`
/// adapters keep the spellings of the runtime they mirror.
#[test]
fn standard_library_modules_define_no_hyphenated_keys() {
    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib");
    // A bracketed string key followed by `:` (a type field) or a single `=`
    // (a table field or an assignment). `==` is a comparison, not a definition.
    let definition =
        regex::Regex::new(r#"\[\s*["']([a-z0-9]+(?:-[a-z0-9]+)+)["']\s*\]\s*(?::|=(?:[^=]|$))"#)
            .unwrap();
    let mut offenders = Vec::new();
    for entry in fs::read_dir(&stdlib).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".luau") || name.starts_with("lune-") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            for found in definition.captures_iter(line) {
                offenders.push(format!("{name}:{}: {}", number + 1, &found[1]));
            }
        }
    }
    assert!(offenders.is_empty(), "hyphenated keys: {offenders:#?}");
}

#[test]
fn the_definition_pattern_separates_definitions_from_lookups() {
    let definition =
        regex::Regex::new(r#"\[\s*["']([a-z0-9]+(?:-[a-z0-9]+)+)["']\s*\]\s*(?::|=(?:[^=]|$))"#)
            .unwrap();
    for defined in [
        r#"["group-by"] = groupBy,"#,
        "['group-by'] = groupBy,",
        r#"[ "group-by" ] = groupBy"#,
        r#"    ["timeout-ms"]: number?,"#,
        r#"result["stdin-bytes"] ="#,
    ] {
        assert!(definition.is_match(defined), "{defined}");
    }
    for lookup in [
        r#"if options["some-key"] == nil then"#,
        r#"local value = headers["content-type"]"#,
        r#"["snake_case"] = 1"#,
    ] {
        assert!(!definition.is_match(lookup), "{lookup}");
    }
}

#[test]
fn fs_read_returns_the_whole_file() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    let data = dir.path().join("data.bin");
    fs::write(&data, b"one\r\n\0two")?;
    fs::write(
        &entry,
        "--!strict\n-- fino: script\nlocal fs = require('@fino/fs')\nlocal host = require('@fino/host')\nlocal ctx, argv = host.arguments(...)\nlocal text = fs.read(ctx, argv[1])\nassert(text == 'one\\r\\n\\0two')\nprint(#text)\n",
    )?;
    let fino = env!("CARGO_BIN_EXE_fino");
    let check = std::process::Command::new(fino)
        .arg("check")
        .arg(&entry)
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let run = std::process::Command::new(fino)
        .arg(&entry)
        .arg(&data)
        .output()?;
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(lf(&run.stdout), b"9\n");
    Ok(())
}
