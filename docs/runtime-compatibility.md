# Lune and Lute compatibility inventory

This first slice covers filesystem access and subprocesses in plain Luau. The fixtures run the same assertions through each runtime's public APIs on macOS arm64. They use disposable files and a Python child process. Running `fino check` directly on the Lune and Lute entries reported unsupported require paths for `@lune/*`, `@lute/fs` and `@std/*` imports. [Runtime foundation epic](https://github.com/joshrotenberg/fino/issues/8)

## Release pins

| Runtime | Stable release | Official macOS arm64 archive | Archive SHA-256 |
| --- | --- | --- | --- |
| Lune | [0.11.2](https://github.com/lune-org/lune/releases/tag/v0.11.2) | `lune-0.11.2-macos-aarch64.zip` | `36f4fddf552d1f18d33dfde431085a57a849f4f76b400dcaeca4d81a95557593` |
| Lute | [1.0.0](https://github.com/luau-lang/lute/releases/tag/v1.0.0) | `lute-macos-aarch64.zip` | `6d120b5d2804e62ab2453565e755d022bd6902307cabcd0fedb4cdcbd4251e84` |

Unpack the tagged release assets and pass their executable paths to the verifier. It checks both upstream `--version` outputs. The archive hashes above identify the downloads used for the macOS arm64 run. The measurements used Fino's debug CLI built at `f4c6c16`. Run these commands from the root of the Fino checkout.

```sh
cargo build --locked
python3 crates/fino/examples/runtime-compat/verify.py \
  --fino ./target/debug/fino --lune /path/to/lune --lute /path/to/lute

./target/debug/fino check crates/fino/examples/runtime-compat/fino.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute.luau
```

The Fino and Lute check commands were run separately and passed. The Lune entry was only run. The fixture compares paths as strings, using a POSIX separator in the Lune adapter. Linux and Windows remain unqualified.

## Filesystem

| Workload | Fino | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Read a file as bytes | `ctx.fs.read` preserves CRLF, NUL and non-UTF-8 bytes. A missing read raises. | `@lune/fs.readFile` passed the same cases. | `@std/fs.readFileToString` passed the same cases. |
| List immediate names and kinds | `@fino/fs.list` returns records with `name` and `kind`. | `readDir` returns names. The adapter calls `isFile` and `isDir` for kind. | `listDirectory` returns records with `name` and `type`, including `"dir"`. |
| Find regular `*.txt` files recursively | `fs.glob(ctx, root, "**/*.txt")` matched both top-level and nested files. | The adapter recurses with `readDir` and applies a suffix filter. | The adapter calls the iterator from `@std/fs.walk` directly and applies a suffix filter. A separate manual test with a generic `for` loop raised a yield-boundary error. |
| Create directory, write and replace a file, read byte size, remove | The current CLI filesystem provider exposes read, list and glob. Mutation and arbitrary path metadata need provider operations. | Passed with `writeDir`, `writeFile`, `metadata`, `removeFile` and `removeDir`. | Passed with `createDirectory`, `writeStringToFile`, `metadata`, `remove` and `removeDirectory`. The probe also exercised `@lute/fs.stat`. |

[Fino provider](../crates/fino/src/fs.rs) · [Lune fs definitions](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-fs/types.d.luau) · [Lute @std/fs](https://github.com/luau-lang/lute/blob/v1.0.0/lute/std/libs/fs.luau) · [Lute @lute/fs definitions](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/fs.luau)

## Subprocesses

The tables describe what the fixtures exercise and note capabilities and omissions found in the pinned APIs. The runnable subprocess cases are captured execution on all three runtimes, one-shot stdin on Fino and Lune, a Fino deadline, and a Lune child handle.

| Workload | Fino | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Capture with argv, cwd, env overlay and nonzero exit | `@fino/process.run(ctx, argv, opts)` reports `success` and `status`. | `@lune/process.exec(program, args, opts)` reports `ok` and `code`. | `@std/process.run(argv, opts)` reports `ok` and `exitcode`. Its script `args` starts with the script filename. |
| Supply one-shot stdin | `input` echoed the supplied bytes and reported completion. | `stdio.stdin` echoed the supplied bytes. | The pinned `run` options offer a stdio mode, with no payload field. |
| Read a running child's output, then reply on its stdin | The current provider returns a completed result. [Inherited output](process-output.md) can forward live output to the parent streams. | `process.create` passed a read/reply handshake, closed stdin, read output to EOF and collected exit status. | The pinned `run` returns a completed result. |
| Set a deadline on a captured run | `timeout-ms` raised the expected deadline error. [The existing Unix integration test](../crates/fino/tests/unix_process.rs#L208) checks child reaping. | No deadline option in `exec`. The `create` handle exposes `kill`. | No deadline option in `run`. |

All three captured the same stdout and stderr, preserved an argument with spaces and an empty argument, selected the requested cwd, overrode one env variable and inherited another, and reported exit status 7. The fixture checks a normal nonzero exit. Signal results and the differences between stream modes still need probes. [Fino process API](process.md) · [Fino cleanup tests](../crates/fino/tests/unix_process.rs) · [Lune process definitions](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-process/types.d.luau) · [Lute process definitions](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/process.luau)

## First compatibility work

- Start with typed facades for `@lune/fs.readFile` and `readDir`, Lute's whole-file read and directory listing, and the captured case of `@lune/process.exec` and `@std/process.run`. The observed argument and result conversions can reuse Fino's providers. The resolver needs to bind the same host capabilities and types for these imports in the checker, CLI and embedded host. Full API support needs separate probes for symlinks, path values, errors and stdio modes.
- Add provider operations for file writes, directory creation and removal, and metadata before exposing upstream APIs that depend on them. Lute's low-level file handles and Lune's interactive child handles need resource lifetimes and cancellation rules in the provider.
- Extend the pinned inventory with scheduler and loopback HTTP fixtures, followed by additional platform runs.
