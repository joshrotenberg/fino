#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(cwd: &Path, args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .current_dir(cwd)
        .env("TERM", "dumb")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn quiet_success(out: Output) {
    assert!(
        out.status.success() && out.stdout.is_empty() && out.stderr.is_empty(),
        "{out:?}"
    );
}

fn no_staging_files(root: &Path) {
    assert!(!std::fs::read_dir(root).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".fennel-compile-")
    }));
}

#[test]
fn named_output_supports_all_sources_and_matches_stdout_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("dist")).unwrap();
    std::fs::write(root.join(".repl.fnl"), "(error :INIT_MUST_NOT_RUN)").unwrap();
    let source = "(macro twice [x] `(+ ,x ,x)) (values (twice 21) nil false \"café 🙂\")";
    std::fs::write(
        root.join("task.fnl"),
        format!("#!/usr/bin/env runner\n{source}"),
    )
    .unwrap();
    let stdout = run(root, &["--compile", "-e", source], b"");
    assert!(
        stdout.status.success() && stdout.stderr.is_empty(),
        "{stdout:?}"
    );
    for args in [
        vec!["--compile", "-o", "dist/café ;?.lua", "task.fnl"],
        vec!["-o", "dist/café ;?.lua", "--compile", "-e", source],
        vec!["--compile", "--output", "dist/café ;?.lua", "-"],
    ] {
        quiet_success(run(
            root,
            &args,
            if args.last() == Some(&"-") {
                source.as_bytes()
            } else {
                b"unused program input"
            },
        ));
        assert_eq!(
            std::fs::read(root.join("dist/café ;?.lua")).unwrap(),
            stdout.stdout
        );
    }
    let lua = mlua::Lua::new();
    let values: mlua::MultiValue = lua
        .load(std::fs::read(root.join("dist/café ;?.lua")).unwrap())
        .eval()
        .unwrap();
    assert_eq!(values.len(), 4);
    assert_eq!(values[0], mlua::Value::Integer(42));
    assert_eq!(values[1], mlua::Value::Nil);
    assert_eq!(values[2], mlua::Value::Boolean(false));
    quiet_success(run(root, &["--compile", "-o", "empty.lua", "-e", ""], b""));
    assert_eq!(std::fs::read(root.join("empty.lua")).unwrap(), b"\n");
    assert_eq!(
        std::fs::metadata(root.join("empty.lua"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let out = run(root, &["--compile", "-o", "-", "-e", source], b"");
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, stdout.stdout);
    quiet_success(run(root, &["--compile", "-o", "./-", "-e", "42"], b""));
    assert_eq!(std::fs::read(root.join("-")).unwrap(), b"return 42\n");
    no_staging_files(root);
    no_staging_files(&root.join("dist"));
}

#[test]
fn replacement_is_atomic_preserves_permissions_and_keeps_old_open_handles() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("result.lua");
    std::fs::write(&path, "ORIGINAL").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let before = std::fs::metadata(&path).unwrap();
    let mut old_reader = std::fs::File::open(&path).unwrap();
    quiet_success(run(
        temp.path(),
        &["--compile", "-o", "result.lua", "-e", "42"],
        b"",
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"return 42\n");
    let after = std::fs::metadata(&path).unwrap();
    assert_ne!((before.dev(), before.ino()), (after.dev(), after.ino()));
    assert_eq!(after.permissions().mode() & 0o777, 0o640);
    let mut original = String::new();
    old_reader.read_to_string(&mut original).unwrap();
    assert_eq!(original, "ORIGINAL");
    no_staging_files(temp.path());
}

#[test]
fn compilation_failures_leave_existing_or_absent_destinations_untouched() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["existing.lua", "new.lua"] {
        if name.starts_with("existing") {
            std::fs::write(temp.path().join(name), "KEEP").unwrap();
        }
        for source in [
            "(",
            "(missing)",
            "(lua \"return )\")",
            "(eval-compiler (error :COMPILE_FAILED))",
        ] {
            let out = run(temp.path(), &["--compile", "-o", name, "-e", source], b"");
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(out.stdout.is_empty() && !out.stderr.is_empty(), "{out:?}");
            if name.starts_with("existing") {
                assert_eq!(std::fs::read(temp.path().join(name)).unwrap(), b"KEEP");
            } else {
                assert!(!temp.path().join(name).exists());
            }
            no_staging_files(temp.path());
        }
    }
    let out = run(
        temp.path(),
        &[
            "--compile",
            "-o",
            "existing.lua",
            "-e",
            "(eval-compiler (print :COMPILER_MESSAGE)) 42",
        ],
        b"",
    );
    assert!(out.status.success() && out.stdout.is_empty(), "{out:?}");
    assert_eq!(out.stderr, b"COMPILER_MESSAGE\n");
    assert_eq!(
        std::fs::read(temp.path().join("existing.lua")).unwrap(),
        b"return 42\n"
    );
}

#[test]
fn output_validation_rejects_aliases_links_special_targets_and_invalid_modes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("source.fnl");
    std::fs::write(&source, "42").unwrap();
    std::fs::hard_link(&source, root.join("hard.lua")).unwrap();
    std::os::unix::fs::symlink("source.fnl", root.join("link.lua")).unwrap();
    std::os::unix::fs::symlink("absent", root.join("dangling.lua")).unwrap();
    std::os::unix::fs::symlink("source.fnl", root.join("input-alias.fnl")).unwrap();
    std::fs::create_dir(root.join("directory.lua")).unwrap();
    std::fs::write(root.join("readonly.lua"), "KEEP").unwrap();
    std::fs::set_permissions(
        root.join("readonly.lua"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    for (target, input) in [
        ("source.fnl", "source.fnl"),
        ("./source.fnl", "source.fnl"),
        ("source.fnl", "input-alias.fnl"),
        ("hard.lua", "source.fnl"),
        ("link.lua", "source.fnl"),
        ("dangling.lua", "source.fnl"),
        ("directory.lua", "source.fnl"),
        ("readonly.lua", "source.fnl"),
        ("absent/out.lua", "source.fnl"),
        ("source.fnl/out.lua", "source.fnl"),
        ("", "source.fnl"),
    ] {
        let out = run(root, &["--compile", "-o", target, input], b"");
        assert_eq!(out.status.code(), Some(1), "{target}: {out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(String::from_utf8(out.stderr).unwrap().contains("output "));
    }
    assert_eq!(std::fs::read(&source).unwrap(), b"42");
    assert_eq!(std::fs::read(root.join("hard.lua")).unwrap(), b"42");
    assert!(
        std::fs::symlink_metadata(root.join("link.lua"))
            .unwrap()
            .is_symlink()
    );
    assert!(
        std::fs::symlink_metadata(root.join("dangling.lua"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(std::fs::read(root.join("readonly.lua")).unwrap(), b"KEEP");
    for args in [
        vec!["-o"],
        vec!["--compile", "-o"],
        vec!["-o", "out.lua", "-e", "42"],
        vec!["--check", "-o", "out.lua", "-e", "42"],
        vec![
            "--compile",
            "-o",
            "one.lua",
            "--output",
            "two.lua",
            "-e",
            "42",
        ],
    ] {
        let out = run(root, &args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }
    let out = run(root, &["-e", "(print ...)", "-o", "not-an-output.lua"], b"");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"-o\tnot-an-output.lua\n");
    assert!(!root.join("not-an-output.lua").exists());
    no_staging_files(root);
}
