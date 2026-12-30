use std::{fs, path::Path};

use fino::{
    Entry,
    mlua::{self, Lua, Table},
};

const INVALID_MODES: &str = r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)
local path = assert(args[1])
for _, mode in {-1, 512, 0.5, 0/0, math.huge} do
    local ok, err = pcall(fs.write_new, ctx, path, "discard", mode)
    assert(not ok and string.find(tostring(err), "integer mode from 0 through 511", 1, true), tostring(err))
    assert(fs.metadata(ctx, path) == nil)
end
"#;

fn run(lua: &Lua, script: &Path, provider: Table, args: &[&Path]) -> mlua::Result<()> {
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from(args.iter().map(|path| path.to_str().unwrap()))?;
    let Entry::Script(script) = fino::load_entry(lua, script)? else {
        panic!("expected a marked script");
    };
    script.call((ctx, args))
}

#[test]
fn invalid_modes_and_missing_host_capability_fail_before_creation() -> mlua::Result<()> {
    let lua = Lua::new();
    let dir = tempfile::tempdir()?;
    let script = dir.path().join("entry.luau");
    let output = dir.path().join("output");
    fs::write(&script, INVALID_MODES)?;
    fino::check_file(&script).unwrap();
    run(&lua, &script, fino::disk_filesystem(&lua)?, &[&output])?;

    fs::write(
        &script,
        r#"-- fino: script
local fs = require("@fino/fs")
local ctx = ...
local ok, err = pcall(fs.write_new, ctx, "output", "discard", 0x180)
assert(not ok and string.find(tostring(err), "host does not provide fs.write_new", 1, true), err)
"#,
    )?;
    let provider = lua.create_table_from([(
        "write",
        lua.create_function(|_, ()| -> mlua::Result<()> {
            panic!("write_new called ordinary write")
        })?,
    )])?;
    run(&lua, &script, provider, &[])?;
    assert!(!output.exists());
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix {
    use std::{
        io,
        os::unix::fs::{PermissionsExt, symlink},
        process::Command,
        sync::Barrier,
        thread,
    };

    use super::*;

    const COPY: &str = r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)
local source, destination = assert(args[1]), assert(args[2])
local info = assert(fs.metadata(ctx, source))
assert(info.kind == "file", "expected a regular source file")
local mode = assert(info.mode)
fs.write_new(ctx, destination, fs.read(ctx, source), mode)
"#;

    fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }

    fn permissions(path: &Path) -> io::Result<u32> {
        Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o777)
    }

    fn assert_no_staging(root: &Path) -> io::Result<()> {
        for entry in fs::read_dir(root)? {
            let name = entry?.file_name();
            assert!(!name.to_string_lossy().starts_with(".fino-write-new-"));
        }
        Ok(())
    }

    #[test]
    fn strict_binary_copy_preserves_private_mode_and_obeys_umask() -> mlua::Result<()> {
        let lua = Lua::new();
        let dir = tempfile::tempdir()?;
        // Linux default ACLs take precedence over umask. Isolate this test.
        #[cfg(target_os = "linux")]
        match rustix::fs::removexattr(dir.path(), "system.posix_acl_default") {
            Ok(()) | Err(rustix::io::Errno::NODATA | rustix::io::Errno::OPNOTSUPP) => {}
            Err(error) => return Err(io::Error::from(error).into()),
        }

        let script = dir.path().join("copy.luau");
        let source = dir.path().join("source");
        let output = dir.path().join("output");
        let bytes = b"private\0\xff\n";
        fs::write(&script, COPY)?;
        fino::check_file(&script).unwrap();
        fs::write(&source, bytes)?;
        set_mode(&source, 0o600)?;
        run(
            &lua,
            &script,
            fino::disk_filesystem(&lua)?,
            &[&source, &output],
        )?;
        assert_eq!(fs::read(&output)?, bytes);
        assert_eq!(permissions(&output)? & !0o600, 0);

        let link = dir.path().join("source-link");
        let rejected_output = dir.path().join("rejected-output");
        symlink(&source, &link)?;
        let rejected = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args([&script, &link, &rejected_output])
            .output()?;
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("expected a regular source file")
        );
        assert!(!rejected_output.exists());

        for (name, mode, mask, expected) in [
            ("private", 0o600, "000", 0o600),
            ("masked", 0o666, "027", 0o640),
            ("zero", 0o600, "777", 0),
        ] {
            set_mode(&source, mode)?;
            let target = dir.path().join(name);
            let cli = Command::new("/bin/sh")
                .args(["-c", r#"umask "$1"; shift; exec "$@""#, "fino-mode", mask])
                .arg(env!("CARGO_BIN_EXE_fino"))
                .args([&script, &source, &target])
                .output()?;
            assert!(cli.status.success(), "{cli:?}");
            assert_eq!(permissions(&target)?, expected);
            if name != "zero" {
                assert_eq!(fs::read(&target)?, bytes);
            }
        }
        Ok(())
    }

    #[test]
    fn metadata_reports_the_entry_mode_and_writes_leave_existing_entries_alone() -> mlua::Result<()>
    {
        let lua = Lua::new();
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("entry.luau");
        fs::write(
            &script,
            r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)
local root = assert(args[1])
assert(fs.metadata(ctx, root .. "/missing") == nil)
for index, name in {"existing", "directory", "link", "dangling"} do
    local path = root .. "/" .. name
    local info = assert(fs.metadata(ctx, path))
    assert(info.mode == tonumber(args[index + 1]), name)
    if name == "link" or name == "dangling" then
        assert(info.kind == "symlink")
    end
    local ok, err = pcall(fs.write_new, ctx, path, "discard", 0x180)
    assert(not ok and string.find(tostring(err), "destination already exists", 1, true), tostring(err))
end
for _, suffix in {"missing/child", "trailing/"} do
    local ok, err = pcall(fs.write_new, ctx, root .. "/" .. suffix, "discard", 0x180)
    assert(not ok and string.find(tostring(err), "fs.write_new", 1, true), tostring(err))
end
"#,
        )?;
        fino::check_file(&script).unwrap();
        let existing = dir.path().join("existing");
        let directory = dir.path().join("directory");
        let link = dir.path().join("link");
        let dangling = dir.path().join("dangling");
        fs::write(&existing, b"keep")?;
        set_mode(&existing, 0o640)?;
        fs::create_dir(&directory)?;
        set_mode(&directory, 0o750)?;
        symlink("existing", &link)?;
        symlink("absent", &dangling)?;
        let modes = [&existing, &directory, &link, &dangling]
            .map(|path| permissions(path).unwrap().to_string());
        let mut args = vec![dir.path()];
        args.extend(modes.iter().map(Path::new));
        run(&lua, &script, fino::disk_filesystem(&lua)?, &args)?;
        assert_eq!(fs::read(&existing)?, b"keep");
        assert_eq!(permissions(&existing)?, 0o640);
        assert_eq!(fs::read_link(&link)?, Path::new("existing"));
        assert_eq!(fs::read_link(&dangling)?, Path::new("absent"));
        assert!(!dir.path().join("absent").exists());
        assert!(!dir.path().join("trailing").exists());
        assert_no_staging(dir.path())?;

        if !rustix::process::geteuid().is_root() {
            let provider = fino::disk_filesystem(&lua)?;
            let create: mlua::Function = provider.get("write_new")?;
            let denied = directory.join("denied");
            set_mode(&directory, 0o500)?;
            let attempt = create.call::<()>((denied.to_str().unwrap(), "discard", 0o600));
            set_mode(&directory, 0o750)?;
            let error = attempt.unwrap_err();
            assert!(error.to_string().contains("Permission denied"), "{error}");
            assert!(!denied.exists());
            assert_no_staging(&directory)?;
        }
        Ok(())
    }

    #[test]
    fn concurrent_writers_leave_one_complete_file() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("output");
        let barrier = Barrier::new(2);
        let outcomes = thread::scope(|scope| {
            let workers = ["first", "second"].map(|payload| {
                let target = &target;
                let barrier = &barrier;
                scope.spawn(move || {
                    let lua = Lua::new();
                    let provider = fino::disk_filesystem(&lua).unwrap();
                    let create: mlua::Function = provider.get("write_new").unwrap();
                    barrier.wait();
                    let result = create.call::<()>((target.to_str().unwrap(), payload, 0o600));
                    result.map(|()| payload).map_err(|error| error.to_string())
                })
            });
            workers.map(|worker| worker.join().unwrap())
        });
        let winner = outcomes
            .iter()
            .find_map(|outcome| outcome.as_ref().ok())
            .unwrap();
        let failure = outcomes
            .iter()
            .find_map(|outcome| outcome.as_ref().err())
            .unwrap();
        assert!(failure.contains("fs.write_new"), "{failure}");
        assert_eq!(fs::read(target)?, winner.as_bytes());
        assert_no_staging(dir.path())?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn inherited_extended_acl_prevents_publication_and_cleans_staging() -> mlua::Result<()> {
        let lua = Lua::new();
        let dir = tempfile::tempdir()?;
        let status = Command::new("/bin/chmod")
            .args(["+a", "everyone allow read,file_inherit"])
            .arg(dir.path())
            .output()?;
        assert!(status.status.success(), "{status:?}");

        let control = dir.path().join("control");
        fs::write(&control, [])?;
        let listing = Command::new("/bin/ls").arg("-le").arg(&control).output()?;
        assert!(listing.status.success(), "{listing:?}");
        assert!(String::from_utf8_lossy(&listing.stdout).contains("inherited allow read"));

        let provider = fino::disk_filesystem(&lua)?;
        let create: mlua::Function = provider.get("write_new")?;
        let dest = dir.path().join("output");
        let error = create
            .call::<()>((dest.to_str().unwrap(), "private", 0o600))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("staging file has an extended ACL"),
            "{error}"
        );
        assert!(!dest.exists());
        assert_no_staging(dir.path())?;
        Ok(())
    }
}

#[cfg(windows)]
#[test]
fn windows_omits_mode_and_rejects_new_writes_before_creation() -> mlua::Result<()> {
    let lua = Lua::new();
    let dir = tempfile::tempdir()?;
    let provider = fino::disk_filesystem(&lua)?;
    let metadata: mlua::Function = provider.get("metadata")?;
    let info: Table = metadata.call(dir.path().to_str().unwrap())?;
    assert!(info.get::<mlua::Value>("mode")?.is_nil());
    let dest = dir.path().join("output");
    let create: mlua::Function = provider.get("write_new")?;
    let error = create
        .call::<()>((dest.to_str().unwrap(), "private", 0o600))
        .unwrap_err();
    assert!(error.to_string().contains("explicit file creation modes"));
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}
