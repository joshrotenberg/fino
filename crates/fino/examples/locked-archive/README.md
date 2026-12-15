# Offline restore fixture for Fino #12

Both probes run on Unix and use the same prefilled, read-only
cache. Supply the raw gzip tar for `synpixel/base64` 3.0.1 (Luau) as a file
named `68964b29d06481f69008c2f67a9b7a7df9a27e8567cc4284f08edf16cd18d889`
directly under `CACHE`. The source identity and both SHA-256 pins are in
[verify.py](verify.py). Nothing is fetched on a miss.

Set `CACHE` to that directory. From the repository root with an existing
Fino binary, run the Python 3.9+ reference.

```sh
python3 -IB crates/fino/examples/locked-archive/verify.py "$CACHE" target/debug/fino
```

Omit the binary for the restore checks alone. The script copies
[reference-project](../reference-project) to a scratch directory and creates the
private request, lock and [alias map](../../../../docs/local-lua-dependencies.md)
there. With Fino, it checks all three entries, runs the two tests and runs
`report`. Its prerequisite decodes the sample through `require("codec")`
before the report prints `sample.txt: 2 lines`.

Both modes verify the fresh install and retry with a wrong member hash.
The original file must retain its identity and bytes. The restore-only
control must exit 0 with empty stderr and print just
`fresh restore and failed update passed`.

```sh
python3 -IB crates/fino/examples/locked-archive/verify.py "$CACHE"
```

With Fino, the script then builds `verify.luau` twice, once with `fino build`
and once with `fino build --bytecode`. Run this on Apple Silicon macOS or
64-bit Linux with execution allowed under `/tmp`. The script moves both
[standalones](../../../../docs/standalone.md) to a fresh recipient directory
and removes the build directory and the entire scratch project, including
`fino.modules.toml` and `vendor/`.

Each app runs with an empty `PATH`. The script first checks both apps from
the recipient directory with and without its sample.

It then runs each app from a separate caller directory. The script puts the
correct `sample.txt` there and writes different bytes to a same-named file
beside the executables. Both apps must exit 0, print exactly
`codec.decode matched sample.txt` followed by a newline, and leave stderr
empty. The apps compare the bytes from `codec.decode` with the caller's file.

Finally, the script puts a valid `sample.txt` beside the executables and
removes the caller's copy. Both apps must exit 1 with empty stdout and a read
error naming `sample.txt` on stderr. This verifies that the relative asset
path is resolved from the caller's working directory after relocation.
Success ends with `relocated source and bytecode codec checks passed`.

## Opt-in Rust probe

The [Rust probe](native-probe/src/main.rs) has its own Cargo workspace.
Cargo must already have the [locked dependencies](native-probe/Cargo.lock)
cached separately from `CACHE`. Run from the repository root.

```sh
cargo run --quiet --offline --locked --target-dir target/locked-archive \
  --manifest-path crates/fino/examples/locked-archive/native-probe/Cargo.toml -- \
  "$CACHE" crates/fino/examples/reference-project target/debug/fino
```

Pass only `"$CACHE"` after `--` for restore alone. With Fino, the probe
uses the same `codec = "./vendor/codec.luau"` alias, checks all three
entries, runs both tests and prints `sample.txt: 2 lines` via `report`.

Rust checks both SHA-256 pins. It accepts exactly four regular GNU tar
entries, one each of `LICENSE`, `README.md`, `lib.luau` and `pesde.toml`,
followed by two zero blocks. It installs only `lib.luau`.

After a fresh restore, Rust rejects a wrong member pin, then removes the
staged name to force a rename failure in `persist`. Both failures must
preserve the installed bytes, device and inode. The retry installs identical
bytes on a new inode and leaves no staging file. Success ends with
`fresh restore, digest rejection, rename failure and retry passed`.

## Limits

Only this flat archive is in scope. The caps are 16 KiB compressed, 64 KiB
expanded and 16 KiB for `lib.luau`. The fixture trusts the pins, local
directories and a single writer. Atomic replacement covers one file without
crash durability. Resolution, cache population and provenance checks are out
of scope. The private lock format and future package commands are provisional.
