use std::path::Path;

use fino::{
    Entry,
    mlua::{self, Lua, Table},
};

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

fn fixture() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/runtime-compat/fino-copy-dir.luau"
    ))
}

fn run_fixture(lua: &Lua, provider: Table, arguments: &[&str]) -> mlua::Result<bool> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let context = lua.create_table_from([("fs", provider)])?;
    let arguments = lua.create_sequence_from(arguments.iter().copied())?;
    let Entry::Script(script) = fino::load_entry(lua, fixture())? else {
        panic!("expected the directory copy script");
    };
    let (ok, failure): (bool, mlua::Value) = script.call((context, arguments))?;
    if !ok {
        // Shown with the failed assertion, so a platform difference names its cause.
        eprintln!("copy_dir fixture failed: {}", failure.to_string()?);
    }
    Ok(ok)
}

#[test]
fn embedded_call_uses_only_the_supplied_copy_directory_operation() -> mlua::Result<()> {
    let lua = Lua::new();
    let provider = lua.create_table_from([(
        "copy_dir",
        lua.create_function(
            |_, (source, destination, options): (String, String, Option<Table>)| {
                assert_eq!(source, "virtual/source");
                assert_eq!(destination, "virtual/destination");
                assert!(options.unwrap().raw_get::<bool>("overwrite")?);
                Ok(())
            },
        )?,
    )])?;
    assert!(run_fixture(
        &lua,
        provider,
        &["virtual/source", "virtual/destination", "overwrite"]
    )?);
    Ok(())
}

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
mod disk {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    use fino::mlua::Function;

    use super::*;

    const PAYLOAD: &[u8] = b"payload\0\xff\n";

    fn copy_provider(lua: &Lua) -> mlua::Result<Function> {
        fino::disk_filesystem(lua)?.raw_get("copy_dir")
    }

    fn path_string(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn overwrite(lua: &Lua) -> mlua::Result<Table> {
        lua.create_table_from([("overwrite", true)])
    }

    #[test]
    fn the_same_strict_script_runs_in_the_cli_and_disk_provider() -> mlua::Result<()> {
        fino::check_file(fixture()).unwrap();
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("source");
        fs::create_dir_all(source.join("nested/empty"))?;
        fs::write(source.join("nested/payload"), PAYLOAD)?;
        fs::set_permissions(&source, fs::Permissions::from_mode(0o500))?;
        fs::set_permissions(source.join("nested"), fs::Permissions::from_mode(0o555))?;
        fs::set_permissions(
            source.join("nested/payload"),
            fs::Permissions::from_mode(0o640),
        )?;
        let cli = tmp.path().join("cli");
        fs::create_dir(&cli)?;
        fs::write(cli.join("old"), b"obsolete")?;
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args([fixture(), &source, &cli])
            .arg("overwrite")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(lf(&output.stdout), b"ok\n");
        assert!(output.stderr.is_empty());
        assert!(!cli.join("old").exists());

        // Replacing a previous copy must also remove its read-only directories.
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args([fixture(), &source, &cli])
            .arg("overwrite")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(lf(&output.stdout), b"ok\n");
        assert!(output.stderr.is_empty());
        assert_eq!(fs::read_dir(tmp.path())?.count(), 2);

        let vm = tmp.path().join("vm");
        let lua = Lua::new();
        assert!(run_fixture(
            &lua,
            fino::disk_filesystem(&lua)?,
            &[path_string(&source), path_string(&vm)]
        )?);
        for target in [source, cli, vm] {
            assert_eq!(fs::read(target.join("nested/payload"))?, PAYLOAD);
            assert!(target.join("nested/empty").is_dir());
            let modes = ["", "nested", "nested/payload"].map(|entry| {
                fs::metadata(target.join(entry))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            });
            fs::set_permissions(&target, fs::Permissions::from_mode(0o700))?;
            fs::set_permissions(target.join("nested"), fs::Permissions::from_mode(0o700))?;
            assert_eq!(modes, [0o500, 0o555, 0o640]);
        }
        Ok(())
    }

    #[test]
    fn rejects_collisions_and_destinations_inside_the_source() -> mlua::Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("source");
        let existing = tmp.path().join("existing");
        fs::create_dir_all(source.join("nested"))?;
        fs::create_dir(&existing)?;
        fs::write(existing.join("keep"), b"original")?;

        let lua = Lua::new();
        let copy = copy_provider(&lua)?;
        for (destination, error) in [
            (existing.clone(), "destination already exists"),
            (source.clone(), "destination already exists"),
            (
                source.join("nested/destination"),
                "cannot copy a directory into itself",
            ),
        ] {
            let result = copy
                .call::<()>((path_string(&source), path_string(&destination)))
                .unwrap_err();
            assert!(result.to_string().contains(error), "{result}");
        }
        assert_eq!(fs::read(existing.join("keep"))?, b"original");
        assert_eq!(fs::read_dir(source.join("nested"))?.count(), 0);
        Ok(())
    }

    #[test]
    fn rejects_replacing_the_source_or_a_parent() -> mlua::Result<()> {
        let tmp = tempfile::tempdir()?;
        let parent = tmp.path().join("parent");
        let source = parent.join("source");
        fs::create_dir_all(&source)?;
        fs::write(source.join("input"), PAYLOAD)?;
        fs::write(parent.join("keep"), b"keep")?;

        let lua = Lua::new();
        let copy = copy_provider(&lua)?;
        for target in [&source, &parent] {
            let error = copy
                .call::<()>((path_string(&source), path_string(target), overwrite(&lua)?))
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("source directory or one of its ancestors")
            );
        }
        let case_alias = parent.join("SOURCE");
        if case_alias.exists() {
            let error = copy
                .call::<()>((
                    path_string(&source),
                    path_string(&case_alias),
                    overwrite(&lua)?,
                ))
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("source directory or one of its ancestors"),
                "{error}"
            );
        }
        assert_eq!(fs::read(source.join("input"))?, PAYLOAD);
        assert_eq!(fs::read(parent.join("keep"))?, b"keep");
        assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn a_failed_staged_replacement_preserves_the_previous_tree_and_allows_retry() -> mlua::Result<()>
    {
        use std::os::unix::{fs::symlink, net::UnixListener};

        let tmp = tempfile::tempdir_in("/tmp")?;
        let source = tmp.path().join("source");
        let destination = tmp.path().join("destination");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(source.join("nested"))?;
        fs::create_dir_all(destination.join("old"))?;
        fs::write(source.join("new"), PAYLOAD)?;
        fs::write(destination.join("old/keep"), b"previous tree")?;
        fs::write(&outside, b"external data")?;
        symlink("../../outside", destination.join("old/link"))?;
        let unsupported = source.join("nested/unsupported");
        let listener = UnixListener::bind(&unsupported)?;

        let lua = Lua::new();
        let copy = copy_provider(&lua)?;
        let paths = (path_string(&source), path_string(&destination));
        let error = copy
            .call::<()>((paths.0, paths.1, overwrite(&lua)?))
            .unwrap_err();
        assert!(
            error.to_string().contains("unsupported source entry"),
            "{error}"
        );
        assert_eq!(fs::read(destination.join("old/keep"))?, b"previous tree");
        assert_eq!(
            fs::read_link(destination.join("old/link"))?,
            Path::new("../../outside")
        );
        assert!(!destination.join("new").exists());
        assert_eq!(fs::read_dir(tmp.path())?.count(), 3);

        drop(listener);
        fs::remove_file(unsupported)?;
        copy.call::<()>((paths.0, paths.1, overwrite(&lua)?))?;
        assert_eq!(fs::read(destination.join("new"))?, PAYLOAD);
        assert!(!destination.join("old").exists());
        assert_eq!(fs::read(source.join("new"))?, PAYLOAD);
        assert_eq!(fs::read(outside)?, b"external data");
        assert_eq!(fs::read_dir(tmp.path())?.count(), 3);
        Ok(())
    }

    #[test]
    #[cfg(target_vendor = "apple")]
    fn cleanup_errors_report_that_publication_already_succeeded() -> mlua::Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("source");
        let destination = tmp.path().join("destination");
        fs::create_dir(&source)?;
        fs::create_dir(&destination)?;
        fs::write(source.join("new"), PAYLOAD)?;
        let old = destination.join("old");
        fs::write(&old, b"old tree")?;
        assert!(
            Command::new("/usr/bin/chflags")
                .arg("uchg")
                .arg(&old)
                .status()?
                .success()
        );

        let lua = Lua::new();
        let result = copy_provider(&lua)?.call::<()>((
            path_string(&source),
            path_string(&destination),
            overwrite(&lua)?,
        ));
        let displaced = fs::read_dir(tmp.path())?
            .filter_map(Result::ok)
            .find(|entry| {
                entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b".fino-copy-dir-")
            })
            .map(|entry| entry.path());
        // Clear the fixture's immutable flag even if publication failed.
        let cleanup = displaced.as_ref().map_or(old, |path| path.join("old"));
        assert!(
            Command::new("/usr/bin/chflags")
                .arg("nouchg")
                .arg(cleanup)
                .status()?
                .success()
        );
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("was replaced, but removing the previous entry"),
            "{error}"
        );
        let displaced = displaced.expect("old destination retained");
        assert!(error.contains(path_string(&displaced.canonicalize()?)));
        assert_eq!(fs::read(displaced.join("old"))?, b"old tree");
        assert_eq!(fs::read(destination.join("new"))?, PAYLOAD);
        Ok(())
    }

    #[test]
    fn copies_link_entries_and_cleans_the_staging_tree_after_failure() -> mlua::Result<()> {
        use std::os::unix::{fs::symlink, net::UnixListener};

        // Unix socket addresses have a short path limit, including when TMPDIR is long.
        let tmp = tempfile::tempdir_in("/tmp")?;
        let source = tmp.path().join("source");
        let target = tmp.path().join("target");
        let output = tmp.path().join("output");
        let missing = source.join("nested/unsupported");
        fs::create_dir_all(source.join("nested"))?;
        fs::write(&target, b"external target")?;
        fs::write(source.join("payload"), PAYLOAD)?;
        symlink("../target", source.join("external-link"))?;
        symlink("missing", source.join("dangling"))?;
        symlink(".", source.join("loop"))?;
        let alias = tmp.path().join("alias");
        symlink("source", &alias)?;
        let listener = UnixListener::bind(&missing)?;

        let lua = Lua::new();
        let copy = copy_provider(&lua)?;
        for (src, dst, message) in [
            (&alias, &output, "expected a directory at the source"),
            (
                &source,
                &alias.join("output"),
                "cannot copy a directory into itself",
            ),
            (&source, &output, "unsupported source entry"),
        ] {
            let error = copy
                .call::<()>((path_string(src), path_string(dst)))
                .unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert!(!output.exists());
            assert_eq!(fs::read_dir(tmp.path())?.count(), 3);
        }
        assert_eq!(fs::read(&target)?, b"external target");

        drop(listener);
        fs::remove_file(missing)?;
        copy.call::<()>((path_string(&source), path_string(&output)))?;
        for (name, expected) in [
            ("external-link", "../target"),
            ("dangling", "missing"),
            ("loop", "."),
        ] {
            assert_eq!(fs::read_link(output.join(name))?, Path::new(expected));
        }
        assert_eq!(fs::read(output.join("payload"))?, PAYLOAD);
        assert_eq!(fs::read(target)?, b"external target");
        assert_eq!(fs::read_dir(tmp.path())?.count(), 4);
        Ok(())
    }

    #[test]
    fn concurrent_copies_publish_only_one_complete_tree() -> mlua::Result<()> {
        use std::{sync::Barrier, thread};

        let tmp = tempfile::tempdir()?;
        let sources = [tmp.path().join("first"), tmp.path().join("second")];
        let destination = tmp.path().join("destination");
        for (index, source) in sources.iter().enumerate() {
            fs::create_dir(source)?;
            fs::write(source.join("payload"), [index as u8; 4096])?;
        }
        let ready = Barrier::new(sources.len());
        let winners = thread::scope(|scope| {
            let attempts = sources.each_ref().map(|source| {
                let destination = &destination;
                let ready = &ready;
                scope.spawn(move || {
                    let lua = Lua::new();
                    let copy = copy_provider(&lua).unwrap();
                    ready.wait();
                    copy.call::<()>((path_string(source), path_string(destination)))
                        .is_ok()
                })
            });
            attempts.map(|attempt| attempt.join().unwrap())
        });
        let winner = match winners {
            [true, false] => 0,
            [false, true] => 1,
            _ => panic!("expected exactly one publisher: {winners:?}"),
        };
        assert_eq!(fs::read(destination.join("payload"))?, [winner; 4096]);
        assert_eq!(fs::read_dir(tmp.path())?.count(), 3);
        Ok(())
    }
}
