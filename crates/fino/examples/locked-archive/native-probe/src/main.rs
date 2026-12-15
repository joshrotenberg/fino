//! Unix-only offline probe for Fino #12.
//! Trust the pins, cache directory, scratch directory and single writer.
//! Atomic visibility for one file, without crash durability guarantees.

use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;

const SOURCE: &str = "https://github.com/pesde-pkg/index synpixel/base64 3.0.1 luau lib.luau";
const ARCHIVE: &str = "68964b29d06481f69008c2f67a9b7a7df9a27e8567cc4284f08edf16cd18d889";
const MODULE: &str = "565a95281088c19543b21cda8149fdc1e0fb34cc5cca29c30678555eb27ada9c";

const MAX_ARCHIVE: u64 = 16 * 1024;
const MAX_EXPANDED: u64 = 64 * 1024;
const MAX_MODULE: u64 = 16 * 1024;
const DEST: &str = "vendor/codec.luau";

const NAMES: [&[u8]; 4] = [b"LICENSE", b"README.md", b"lib.luau", b"pesde.toml"];

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn bounded(reader: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(invalid("input exceeds byte limit"));
    }
    Ok(data)
}

fn regular_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    // Reject symlinks, directories, FIFOs and devices before opening.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("expected a regular file"));
    }
    bounded(File::open(path)?, limit)
}

fn read_member(blob: &[u8]) -> io::Result<Vec<u8>> {
    // Consume gzip through EOF, including trailer validation.
    let raw = bounded(MultiGzDecoder::new(blob), MAX_EXPANDED)?;
    let mut archive = tar::Archive::new(raw.as_slice());
    let mut remaining = HashSet::from(NAMES);
    let mut selected = None;

    // Raw iteration exposes GNU long names, PAX overrides and sparse
    // records as entries. None are permitted by this pinned fixture.
    for result in archive.entries()?.raw(true) {
        let entry = result?;
        let header = entry.header();
        let gnu = header
            .as_gnu()
            .ok_or_else(|| invalid("unexpected tar header format"))?;
        let name = header.path_bytes();

        // Compare bytes before any filesystem path normalization.
        // Removing the name also rejects duplicate entries.
        if !header.entry_type().is_file()
            || !remaining.remove(&*name)
            || gnu.name[name.len()..].iter().any(|&b| b != 0)
            || gnu.linkname.iter().any(|&b| b != 0)
        {
            return Err(invalid("unsafe, alternate or duplicate tar entry"));
        }

        if &*name == b"lib.luau" {
            let size = entry.size();
            if selected.is_some() || !(1..=MAX_MODULE).contains(&size) {
                return Err(invalid("invalid lib.luau entry"));
            }

            let data = bounded(entry, MAX_MODULE)?;
            if data.len() as u64 != size {
                return Err(invalid("truncated lib.luau"));
            }
            selected = Some(data);
        }
        // The iterator skips other payloads without extracting them.
    }

    // tar consumes the first zero header. This particular archive
    // has exactly one further zero block and no trailing data.
    if !remaining.is_empty() || archive.into_inner() != [0u8; 512] {
        return Err(invalid("unexpected archive layout or trailer"));
    }

    selected.ok_or_else(|| invalid("missing lib.luau"))
}

fn lock_text(module: &str) -> String {
    format!("{SOURCE}\n{ARCHIVE}\n{module}\n")
}

fn verified_module(project: &Path, cache: &Path) -> io::Result<Vec<u8>> {
    let request = regular_file(&project.join("codec.request"), 512)?;
    let lock = regular_file(&project.join("codec.lock"), 512)?;
    let prefix = format!("{SOURCE}\n{ARCHIVE}\n");

    if request != format!("{SOURCE}\n").as_bytes() {
        return Err(invalid("unexpected source request"));
    }

    let member_pin = lock
        .strip_prefix(prefix.as_bytes())
        .and_then(|s| s.strip_suffix(b"\n"))
        .ok_or_else(|| invalid("unexpected source or archive pin"))?;

    if member_pin.len() != 64
        || !member_pin
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    {
        return Err(invalid("invalid module pin"));
    }

    // The cache key is compiled in, never supplied by the lock.
    let blob = regular_file(&cache.join(ARCHIVE), MAX_ARCHIVE)?;
    if digest(&blob) != ARCHIVE {
        return Err(invalid("archive SHA-256 mismatch"));
    }

    let module = read_member(&blob)?;
    let actual = digest(&module);

    // A modified private lock cannot authorize different module bytes.
    if actual != MODULE || actual.as_bytes() != member_pin {
        return Err(invalid("module SHA-256 mismatch"));
    }

    Ok(module)
}

fn stage(project: &Path, cache: &Path) -> io::Result<NamedTempFile> {
    let module = verified_module(project, cache)?;
    let vendor = project.join("vendor");

    if !fs::symlink_metadata(&vendor)?.is_dir() {
        return Err(invalid("vendor must be a real directory"));
    }

    let mut staged = NamedTempFile::new_in(&vendor)?;
    staged.write_all(&module)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn publish(project: &Path, staged: NamedTempFile) -> io::Result<()> {
    // Same-directory Unix rename. Never unlink or truncate the old module.
    // PersistError converts to io::Error and drops the failed temporary file.
    staged.persist(project.join(DEST))?;
    Ok(())
}

fn restore(project: &Path, cache: &Path) -> io::Result<()> {
    publish(project, stage(project, cache)?)
}

fn exercise_fino(project: &Path, reference: &Path, fino: &Path) -> io::Result<()> {
    let fino = fs::canonicalize(fino)?;
    fs::create_dir(project.join("src"))?;
    fs::create_dir(project.join("tests"))?;

    for path in [
        "fino.toml",
        "main.luau",
        "sample.txt",
        "src/lines.luau",
        "tests/lines.test.luau",
    ] {
        fs::copy(reference.join(path), project.join(path))?;
    }

    fs::write(
        project.join("verify.luau"),
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local codec = require("codec")
local ctx = host.arguments(...)
local decoded = codec.decode(buffer.fromstring("dGVhCmNvZmZlZQo="))
assert(buffer.tostring(decoded) == ctx.fs.read("sample.txt"))
"#,
    )?;

    let commands: [&[&str]; 5] = [
        &["check", "verify.luau"],
        &["check", "main.luau"],
        &["check", "tests/lines.test.luau"],
        &["test", "--json"],
        &["tasks", "run", "report"],
    ];

    for args in commands {
        let status = Command::new(&fino)
            .current_dir(project)
            .args(args)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "Fino {args:?} failed with {status}"
            )));
        }
    }
    Ok(())
}

fn identity(meta: &fs::Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

fn main() -> io::Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let (cache, demo) = match args.as_slice() {
        [cache] => (cache, None),
        [cache, reference, fino] => (cache, Some((reference, fino))),
        _ => {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "usage: probe CACHE [REFERENCE_PROJECT FINO]",
            ));
        }
    };

    if !fs::symlink_metadata(cache)?.is_dir() {
        return Err(invalid("cache must be a real directory"));
    }

    let scratch = tempfile::Builder::new()
        .prefix("fino-codec-rust-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let project = scratch.path();
    let lock = project.join("codec.lock");
    let dest = project.join(DEST);

    fs::create_dir(project.join("vendor"))?;
    fs::write(project.join("codec.request"), format!("{SOURCE}\n"))?;
    fs::write(&lock, lock_text(MODULE))?;
    fs::write(
        project.join("fino.modules.toml"),
        "[aliases]\ncodec = \"./vendor/codec.luau\"\n",
    )?;

    // Positive control: fresh installation.
    assert!(!dest.try_exists()?);
    restore(project, cache)?;
    let original = regular_file(&dest, MAX_MODULE)?;
    assert_eq!(digest(&original), MODULE);

    // Keep the old inode alive throughout the identity checks.
    let installed = File::open(&dest)?;
    let before = identity(&installed.metadata()?);

    let unchanged = || -> io::Result<()> {
        assert_eq!(identity(&fs::symlink_metadata(&dest)?), before);
        assert!(regular_file(&dest, MAX_MODULE)? == original);
        Ok(())
    };

    if let Some((reference, fino)) = demo {
        exercise_fino(project, reference, fino)?;
        unchanged()?;
    }

    // Negative control 1: genuine archive, wrong private member pin.
    fs::write(&lock, lock_text(&"0".repeat(64)))?;
    let err = restore(project, cache).expect_err("accepted wrong member pin");
    assert_eq!(err.kind(), ErrorKind::InvalidData);
    assert_eq!(err.to_string(), "module SHA-256 mismatch");
    unchanged()?;

    // Negative control 2: force a real rename failure after successful
    // validation and staging. Remove only the disposable staging name.
    fs::write(&lock, lock_text(MODULE))?;
    let staged = stage(project, cache)?;
    fs::remove_file(staged.path())?;
    let err = publish(project, staged).expect_err("published missing stage");
    assert_eq!(err.kind(), ErrorKind::NotFound);
    unchanged()?;

    // Positive control: replacement must actually change file identity.
    restore(project, cache)?;
    assert_ne!(identity(&fs::symlink_metadata(&dest)?), before);
    assert!(regular_file(&dest, MAX_MODULE)? == original);
    assert_eq!(fs::read_dir(project.join("vendor"))?.count(), 1);

    println!("fresh restore, digest rejection, rename failure and retry passed");
    Ok(())
}
