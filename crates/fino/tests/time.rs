use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-time.luau"
);
const RESULT: &str = "offsets, leap day, Unix milliseconds and UTC formatting";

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
        panic!("expected a script");
    };
    assert_eq!(script.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn times_round_trip_across_the_supported_utc_range() -> mlua::Result<()> {
    let lua = Lua::new();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/time')")?;
    let module = fino::load_module(&lua, &path)?;
    let parse: Function = module.raw_get("parse_rfc3339")?;
    let format: Function = module.raw_get("format_rfc3339")?;
    for (local_time, offset) in [
        ("1970-01-01T01:30:00", "+01:30"),
        ("1969-12-31T22:30:00", "-01:30"),
    ] {
        for (fraction, expected) in [("5", 500.0), ("25", 250.0), ("125", 125.0)] {
            let input = format!("{local_time}.{fraction}{offset}");
            assert_eq!(parse.call::<f64>(input.as_str())?, expected, "{input}");
        }
    }
    for (input, expected, canonical) in [
        (
            "0000-01-01T00:00:00Z",
            -62_167_219_200_000i64,
            "0000-01-01T00:00:00Z",
        ),
        (
            "0000-01-01T00:01:00.0+00:01",
            -62_167_219_200_000,
            "0000-01-01T00:00:00Z",
        ),
        (
            "9999-12-31T23:59:59.999Z",
            253_402_300_799_999,
            "9999-12-31T23:59:59.999Z",
        ),
        (
            "9999-12-31T23:58:59.999-00:01",
            253_402_300_799_999,
            "9999-12-31T23:59:59.999Z",
        ),
        ("1970-01-01t00:00:00z", 0, "1970-01-01T00:00:00Z"),
        ("1970-01-01T23:59:00+23:59", 0, "1970-01-01T00:00:00Z"),
        (
            "1970-01-01T00:00:00.100-00:00",
            100,
            "1970-01-01T00:00:00.1Z",
        ),
        ("1969-12-31T23:59:59.99Z", -10, "1969-12-31T23:59:59.99Z"),
    ] {
        assert_eq!(parse.call::<f64>(input)?, expected as f64, "{input}");
        assert_eq!(
            format.call::<String>(expected as f64)?,
            canonical,
            "{input}"
        );
        assert_eq!(
            parse.call::<f64>(canonical)?,
            expected as f64,
            "{canonical}"
        );
    }
    for input in [
        "0000-01-01T00:00:00+00:01",
        "9999-12-31T23:59:59-00:01",
        "1970-01-01T00:00:00.0001Z",
        "1970-01-01T00:00:00.0000Z",
        "1970-01-01T00:00:00.1234+01:30",
        "1970-01-01T00:00:00.1234-01:30",
        "2000-01-01T24:00:00Z",
        "1900-02-29T00:00:00Z",
        "2016-12-31T23:59:60Z",
        "2020-01-01T00:00:00+24:00",
        "2020-01-01T00:00:00-00:60",
        "1970-01-01 00:00:00Z",
        "1970-01-01T00:00:00",
        "1970-01-01T00:00:00Z!",
    ] {
        let err = parse.call::<Value>(input).unwrap_err().to_string();
        assert!(err.contains("time.parse_rfc3339:"), "{input}: {err}");
    }
    for millis in [
        -62_167_219_200_001.,
        253_402_300_800_000.,
        0.5,
        f64::NAN,
        f64::INFINITY,
    ] {
        let err = format.call::<Value>(millis).unwrap_err().to_string();
        assert!(err.contains("expected integral Unix milliseconds"), "{err}");
    }
    assert!(module.is_readonly());
    assert!(
        parse
            .call::<Value>(0)
            .unwrap_err()
            .to_string()
            .contains("expects a string")
    );
    assert!(
        format
            .call::<Value>("0")
            .unwrap_err()
            .to_string()
            .contains("expects a number")
    );
    Ok(())
}

#[test]
fn now_is_the_system_clock_in_whole_milliseconds() -> mlua::Result<()> {
    let lua = Lua::new();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("now.luau");
    fs::write(
        &path,
        "--!strict\nlocal time = require('@fino/time')\nlocal now: number = time.now()\n\
         assert(time.parse_rfc3339(time.format_rfc3339(now)) == now)\nreturn {now = now}",
    )?;
    fino::check_file(&path).unwrap();
    let millis = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as f64
    };
    let before = millis();
    let now: f64 = fino::load_module(&lua, &path)?.raw_get("now")?;
    let after = millis();
    assert_eq!(now.fract(), 0.0);
    assert!(before <= now && now <= after, "{before} {now} {after}");
    Ok(())
}

#[test]
fn checker_exposes_string_and_millisecond_signatures() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal t = require('@fino/time')\n";
    fs::write(
        &path,
        format!(
            "{prefix}local n: number = t.parse_rfc3339('1970-01-01T00:00:00Z')\nlocal s: string = t.format_rfc3339(n)\nreturn s"
        ),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "t.parse_rfc3339(0)",
        "local s: string = t.now()",
        "t.now(0)",
        "t.format_rfc3339('0')",
        "local s: string = t.parse_rfc3339('')",
        "t.format_rfc3339 = t.format_rfc3339",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}
