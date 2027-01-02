use std::{path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Lua},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/list-marks.luau"
);
const RESULT: &str = "empty lists and empty maps kept between json, toml and yaml";

#[test]
fn strict_fixture_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    for args in [vec!["check", FIXTURE], vec![FIXTURE]] {
        let out = Command::new(cli).args(&args).output()?;
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        if args.len() == 1 {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), RESULT);
        }
    }
    let lua = Lua::new();
    let Entry::Script(entry) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected a script")
    };
    assert_eq!(entry.call::<String>(())?, RESULT);
    Ok(())
}
