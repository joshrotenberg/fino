use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, LuaString, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-gzip.luau"
);
const RESULT: &str = "binary round trip, external member, trailers and concatenation";

#[test]
fn strict_workload_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "{checked:?}"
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
fn bounds_output_across_members_and_validates_the_last_trailer() -> mlua::Result<()> {
    let lua = Lua::new();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/gzip')")?;
    let module = fino::load_module(&lua, &path)?;
    let compress: Function = module.raw_get("compress")?;
    let decompress: Function = module.raw_get("decompress")?;
    assert!(module.is_readonly());

    let empty: LuaString = compress.call("")?;
    let empty = empty.as_bytes();
    let invalid = "gzip.decompress: invalid gzip header";
    let eof = format!("gzip.decompress: {}", std::io::ErrorKind::UnexpectedEof);
    for (input, expected) in [
        (b"notgzip".as_slice(), invalid),
        (b"x", invalid),
        (b"\x1f\x00", invalid),
        (&empty[..0], eof.as_str()),
        (&empty[..1], eof.as_str()),
        (&empty[..2], eof.as_str()),
        (&empty[..9], eof.as_str()),
    ] {
        let err = decompress
            .call::<Value>(lua.create_string(input)?)
            .unwrap_err();
        assert!(err.to_string().contains(expected), "{input:?}: {err}");
    }

    // Optional extra fields let a valid stream reach the exact compressed
    // input limit without exceeding the decoded output limit.
    let member_len = 64 * 1024;
    let extra = member_len - empty.len() - 2;
    let mut padded_member = empty[..10].to_vec();
    padded_member[3] |= 4; // FEXTRA
    padded_member.extend_from_slice(&(extra as u16).to_le_bytes());
    padded_member.resize(padded_member.len() + extra, 0);
    padded_member.extend_from_slice(&empty[10..]);
    let padded = padded_member.repeat(80);
    assert_eq!(padded.len(), 5 * 1024 * 1024);
    assert_eq!(decompress.call::<String>(lua.create_string(padded)?)?, "");

    let raw_len = 4 * 1024 * 1024;
    let raw: Vec<_> = (0..=255u8).cycle().take(raw_len).collect();
    let member: LuaString = compress.call(lua.create_string(&raw)?)?;
    let decoded: LuaString = decompress.call(member.clone())?;
    assert_eq!(decoded.as_bytes().as_ref(), raw.as_slice());
    let one: LuaString = compress.call("x")?;
    let one_bytes = one.as_bytes();
    for junk in [b"\0\0".as_slice(), &[0; 12], b"\x1f\x00", b"tail"] {
        let input = [one_bytes.as_ref(), junk].concat();
        let error = decompress
            .call::<Value>(lua.create_string(input)?)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("gzip.decompress: trailing data after gzip stream"),
            "{junk:?}: {error}"
        );
    }

    let second: LuaString = compress.call("yz")?;
    let second_bytes = second.as_bytes();
    let mixed = [
        empty.as_ref(),
        one_bytes.as_ref(),
        empty.as_ref(),
        second_bytes.as_ref(),
        empty.as_ref(),
    ]
    .concat();
    assert_eq!(decompress.call::<String>(lua.create_string(mixed)?)?, "xyz");

    let joined = [member.as_bytes().as_ref(), one.as_bytes().as_ref()].concat();
    let error = decompress
        .call::<Value>(lua.create_string(joined)?)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("gzip.decompress: output exceeds 4 MiB"),
        "{error}"
    );

    // A shortened footer or an incorrect ISIZE in the second member invalidates
    // the entire result, even though the first member was decoded successfully.
    let two = [one_bytes.as_ref(), second_bytes.as_ref()].concat();
    let mut wrong_header = two.clone();
    wrong_header[one_bytes.len() + 2] = 0; // Unsupported compression method.
    let mut wrong_crc = two.clone();
    wrong_crc[two.len() - 8] ^= 1;
    let mut wrong_size = two.clone();
    *wrong_size.last_mut().unwrap() ^= 1;
    let checksum = "gzip.decompress: corrupt gzip stream does not have a matching checksum";
    for (bad, expected) in [
        (wrong_header.as_slice(), invalid),
        (wrong_crc.as_slice(), checksum),
        (wrong_size.as_slice(), checksum),
        (&two[..one_bytes.len() + 1], eof.as_str()),
        (&two[..one_bytes.len() + 2], eof.as_str()),
        (&two[..two.len() - 1], eof.as_str()),
    ] {
        let err = decompress
            .call::<Value>(lua.create_string(bad)?)
            .unwrap_err();
        assert!(err.to_string().contains(expected), "{bad:?}: {err}");
    }
    for (f, input, expected) in [
        (
            &compress,
            Value::String(lua.create_string(vec![0; raw_len + 1])?),
            "gzip.compress: input exceeds 4 MiB",
        ),
        (
            &decompress,
            Value::String(lua.create_string(vec![0; 5 * 1024 * 1024 + 1])?),
            "gzip.decompress: input exceeds 5 MiB",
        ),
        (
            &compress,
            Value::Integer(13),
            "gzip.compress expects a byte string",
        ),
        (
            &decompress,
            Value::Integer(13),
            "gzip.decompress expects a byte string",
        ),
    ] {
        let err = f.call::<Value>(input).unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
    }
    assert_eq!(decompress.call::<String>(one)?, "x");
    Ok(())
}

#[test]
fn checker_exposes_binary_string_inputs_and_results() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal gz = require('@fino/gzip')\n";
    fs::write(
        &path,
        format!("{prefix}local s: string = gz.decompress(gz.compress('hello'))\nreturn s"),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "gz.compress(42)",
        "gz.decompress(buffer.create(1))",
        "local n: number = gz.compress('')",
        "gz.decompress = gz.decompress",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}
