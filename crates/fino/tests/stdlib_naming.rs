use std::fs;
use std::path::Path;

/// Public names in the standard library use snake_case. A hyphenated key needs
/// index syntax in Luau, so no `@fino/*` module may define one. The `lune-*`
/// adapters keep the spellings of the runtime they mirror.
#[test]
fn standard_library_modules_define_no_hyphenated_keys() {
    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib");
    let mut offenders = Vec::new();
    for entry in fs::read_dir(&stdlib).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".luau") || name.starts_with("lune-") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            let mut rest = line;
            while let Some(start) = rest.find("[\"") {
                let after = &rest[start + 2..];
                let Some(end) = after.find("\"]") else { break };
                let key = &after[..end];
                let defined = after[end + 2..].trim_start().starts_with([':', '=']);
                let hyphenated = key.contains('-')
                    && key
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                if defined && hyphenated {
                    offenders.push(format!("{name}:{}: {key}", number + 1));
                }
                rest = &after[end + 2..];
            }
        }
    }
    assert!(offenders.is_empty(), "hyphenated keys: {offenders:#?}");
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
    assert_eq!(run.stdout, b"9\n");
    Ok(())
}
