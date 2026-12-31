# Lune and Lute compatibility inventory

This is the starting inventory for coverage of the runtime libraries in the pinned releases. The library table records families. Individual commands, APIs, supported platforms, and migration paths are tracked as their fixtures are added. The current fixtures compare filesystem and path operations, subprocesses, scheduling, and loopback HTTP in plain Luau. They run on macOS arm64 and use disposable files, a Python child process, and loopback-only listeners. Fino provides the read-only `@lune/fs` adapter and `exec` from `@lune/process`. [Milestone criteria](runtime-plan.md#lune-and-lute-coverage) · [Tracking issue #8](https://github.com/joshrotenberg/fino/issues/8)

## Release pins

| Runtime | Stable release | Official macOS arm64 archive | Archive SHA-256 |
| --- | --- | --- | --- |
| Lune | [0.11.2](https://github.com/lune-org/lune/releases/tag/v0.11.2) | `lune-0.11.2-macos-aarch64.zip` | `36f4fddf552d1f18d33dfde431085a57a849f4f76b400dcaeca4d81a95557593` |
| Lute | [1.0.0](https://github.com/luau-lang/lute/releases/tag/v1.0.0) | `lute-macos-aarch64.zip` | `6d120b5d2804e62ab2453565e755d022bd6902307cabcd0fedb4cdcbd4251e84` |

Unpack the tagged release assets and pass their executable paths to the verifier. It checks both upstream `--version` outputs. The archive hashes above identify the downloads used for the macOS arm64 compatibility runs. Run these commands from the root of the Fino checkout.

```sh
cargo build --locked
python3 crates/fino/examples/runtime-compat/verify.py \
  --fino ./target/debug/fino --lune /path/to/lune --lute /path/to/lute

./target/debug/fino check crates/fino/examples/runtime-compat/fino.luau
./target/debug/fino check crates/fino/examples/runtime-compat/lune-fs.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-paths.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-mkdir.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-rmdir.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-remove-file.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-copy-file.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-copy-dir.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-move-file.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-symlinks.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-hard-links.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-lune-process-exec.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-scheduler.luau
./target/debug/fino check crates/fino/examples/task-scope.luau
./target/debug/fino check crates/fino/examples/http-loopback.luau
./target/debug/fino check crates/fino/examples/runtime-compat/fino-http-redirects.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-scheduler.luau crates/fino/examples/runtime-compat/lute-http.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-http-redirects.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-paths.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-mkdir.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-rmdir.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-remove-file.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-copy-file.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-copy-dir.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-move-file.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-symlinks.luau
/path/to/lute check crates/fino/examples/runtime-compat/lute-hard-links.luau
```

The Fino and Lute check commands were run separately and passed. The Lune entries were run. The filesystem fixture compares paths as strings and uses a POSIX separator in the Lune adapter. The upstream fixtures have been verified on macOS arm64. [Fino platform qualification](runtime-qualification.md)

## Library and CLI inventory

The table lists the public families in the pinned binaries and the nearest Fino entry point or gap. The sections below identify the subset exercised by the fixtures. [Lune standard libraries](https://github.com/lune-org/lune/tree/v0.11.2/crates/lune-std) · [Lute native definitions](https://github.com/luau-lang/lute/tree/v1.0.0/definitions) · [Lute standard library](https://github.com/luau-lang/lute/tree/v1.0.0/lute/std/libs)

| Surface | Lune 0.11.2 | Lute 1.0.0 | Fino |
| --- | --- | --- | --- |
| Run and package | `run`, `list`, `build`, `repl` | `run`, `compile` | Saved and inline scripts, `-i`, `tasks`, `build` |
| Check and edit | `setup` for editor types | `check`, `setup`, `lint`, `transform`; `@std/test` | Embedded `check` and a CLI test runner. Editor setup and an `@std/test` adapter remain open. Lint and transforms are [out of scope](runtime-plan.md#lune-and-lute-coverage) for now. |
| Files, paths, terminal | `fs`, `stdio` | `@std/{fs,path,io}`, `@lute/{fs,io}` | `@fino/{fs,path,io}`; read-only `@lune/fs` adapter |
| Process and host | `process` | `@std/{process,system,task,time}`, `@lute/{process,system,task,time}` | `@fino/{host,env,process,task}`; general system and clock APIs pending |
| Network | `net` | `@std/net`, `@lute/net` and native client/server modules | `@fino/http` provides HTTP and WebSocket clients with outbound TLS, plus plain loopback listeners. `@fino/sse` reads Server-Sent Events. `@fino/tcp` provides plain and TLS outbound streams and IPv4 loopback listeners. |
| Data and utilities | `datetime`, `regex`, `serde` | `@std/{json,stringext,tableext}`, `@lute/crypto` | `@fino/{json,csv,toml,yaml,array,regex,time,base64,gzip,hash}` |
| Language and runtime tools | `luau`, `roblox` | `@std/{luau,syntax}`, `@lute/{luau,vm}` | Embedded compiler and analyzer; no script-facing syntax or VM API. Roblox assets are [out of scope](runtime-plan.md#lune-and-lute-coverage) for now. |

## TOML decoding

On macOS arm64 the shared fixture decoded nested tables, ordered arrays, an array of tables, scalar values, and both safe-integer boundaries in Fino and Lune 0.11.2. Both reported line 2, column 7 for a malformed value after a quoted non-ASCII key. The Fino CLI and a caller-owned Rust VM checked and ran the same strict entry. [Shared fixture](../crates/fino/examples/runtime-compat/toml-workload.luau) · [CLI and Rust tests](../crates/fino/tests/toml.rs)

| Case | Fino `@fino/toml.decode` | Lune 0.11.2 `@lune/serde.decode("toml", text)` |
| --- | --- | --- |
| Date, time and date-time | String with the original TOML spelling | Table with a string at `$__toml_private_datetime` |
| `1979-05-27 07:32:00.100-07:00` | Preserved the space separator and fractional precision | Formatted the wrapped value as `1979-05-27T07:32:00.1-07:00` |
| Integer `9007199254740993` | Raised a safe-integer range error | Returned `9007199254740992` |

Lute 1.0.0 could not run the decoding workload. Imports of `@std/toml`, `@lute/toml` and `@lune/serde` all failed in the pinned binary. [Lute probe](../crates/fino/examples/runtime-compat/lute-toml.luau)

### TOML encoding

On macOS arm64, Fino and Lune 0.11.2 both encoded and decoded the same configuration with a nested array of job tables, UTF-8 text, an embedded quote and a newline. Fino also verified the two empty container shapes, a date literal and a date-looking string in the CLI and Rust host. Lune wrote an empty Luau table as a TOML table and accepted its decoded date wrapper as encoder input. The Lute 1.0.0 import probe above applies to encoding as well. [Shared workload](../crates/fino/examples/runtime-compat/toml-encode-workload.luau) · [Lune adapter](../crates/fino/examples/runtime-compat/lune-toml-encode.luau)

## YAML decoding

On macOS arm64, Fino and Lune 0.11.2 decoded the same nested job configuration and located its malformed flow sequence on line 2. Fino reported character column 11 at the offending closing brace. Lune reported column 10. Fino preserved an interior null using `yaml.null` and the quoted value `"true"` as a string. Lune left a hole in the sequence and returned boolean true for the quoted value. The Lute 1.0.0 probe verified resolution errors for `@std/yaml`, `@lute/yaml` and `@lune/serde`. [Shared workload](../crates/fino/examples/runtime-compat/yaml-workload.luau) · [Lute probe](../crates/fino/examples/runtime-compat/lute-yaml.luau)

## Regular-expression matching

Fino and Lune 0.11.2 found the same first Unicode match at byte positions 5 through 8, returned an empty match at the end of a multibyte string, returned nil on a miss and rejected an unclosed character class. The Fino API compiles the pattern on each call. Lune lets callers reuse a compiled expression through `regex.new(pattern):find(text)`. On macOS arm64, the Lute 1.0.0 probe verified resolution errors for `@std/regex`, `@lute/regex` and `@lune/regex`. [Shared workload](../crates/fino/examples/runtime-compat/regex-workload.luau) · [Lute probe](../crates/fino/examples/runtime-compat/lute-regex.luau)

Fino accepts counted repetitions such as `\w{3,32}` and `[\w.+-]{1,64}` with short inputs. The approximate compiled-size limit is 4 MiB through 256 KiB of input and falls inversely with input bytes to 1 MiB at the 1 MiB input limit. A compiled-size error suggests a narrower class such as `[A-Za-z0-9_]` when ASCII is sufficient. The ceiling depends on the compiled pattern, so there is no single maximum repetition count.

## Timestamp conversion

On macOS arm64, Fino and Lune 0.11.2 parsed the same offset timestamps, including a leap day and the millisecond before the Unix epoch. Fino formatted UTC with `Z` and Lune used `+00:00`. Both parsed the pre-epoch string as −1 ms. Formatting −1 ms in Fino reproduced the instant. Lune’s `fromUnixTimestamp(-0.001)` produced the epoch. Lune accepted a four-digit fraction and exposed zero through `unixTimestampMillis` for an instant 0.1 ms after the epoch. Fino rejected that precision. The Lute 1.0.0 probe found clocks and durations in `@std/time` and `@lute/time`, and verified the absence of the probed timestamp converters and datetime modules. [Shared workload](../crates/fino/examples/runtime-compat/time-workload.luau) · [Lute probe](../crates/fino/examples/runtime-compat/lute-time.luau)

## Base64 encoding

On macOS arm64, Fino passed the RFC 4648 vectors and binary round trips and rejected malformed padding, invalid characters and nonzero pad bits. Lune 0.11.2 rejected `base64` as a serde encode/decode format and could not resolve `@lune/base64`. An ordinary disk script on Lute 1.0.0 could not import `@std/base64`, `@lute/base64` or `@batteries/base64`. We also ran Lute's tagged `batteries/base64.luau` source as a relative module in the pinned CLI. With its buffer inputs and outputs adapted to strings, it passed the shared vectors and accepted missing and excess padding for `Zg==`. [Shared workload](../crates/fino/examples/runtime-compat/base64-workload.luau) · [Lute 1.0.0 battery](https://github.com/luau-lang/lute/blob/v1.0.0/batteries/base64.luau)

## Gzip compression

On macOS arm64, Fino and Lune 0.11.2 round-tripped binary strings and empty payloads, decoded a Python-produced gzip member and rejected a damaged CRC or a truncated trailer. Fino decoded all concatenated members and rejected trailing junk. Lune’s `serde.decompress("gzip", bytes)` returned the first member’s bytes in both cases. The Lute 1.0.0 probe verified resolution errors for the gzip and compression imports under `@std` and `@lute`, and for `@lune/serde`. [Shared workload](../crates/fino/examples/runtime-compat/gzip-workload.luau) · [Lute probe](../crates/fino/examples/runtime-compat/lute-gzip.luau)

## SHA-256 checksums

On macOS arm64, Fino, Lune 0.11.2 and Lute 1.0.0 produced the same digests for empty, ASCII and binary inputs and for lengths on either side of SHA-256 padding and block boundaries. Fino’s `hash.sha256(bytes)` and Lune’s `serde.hash("sha256", bytes)` returned lowercase hexadecimal text. Lute’s `crypto.digest(crypto.hash.sha256, bytes)` returned 32 bytes in a buffer. The Lute adapter converted each byte to two hex digits for the shared assertions. [Shared vectors](../crates/fino/examples/runtime-compat/hash-workload.luau) · [Lute adapter](../crates/fino/examples/runtime-compat/lute-hash.luau)

## Filesystem

The [shared workload](../crates/fino/examples/runtime-compat/workload.luau) reads all three bytes of `binary.bin` using Fino’s `ctx.fs.read`, Lune 0.11.2’s `@lune/fs.readFile` and Lute 1.0.0’s `@std/fs.readFileToString`. These whole-file calls pass only the path.

The [Fino fixture](../crates/fino/examples/runtime-compat/fino.luau) also calls `@fino/fs.read_bounded(ctx, path, maxBytes)` on the same file. It checks that a 3-byte limit returns all three bytes, a 2-byte limit raises `input exceeds 2 bytes`, and a retry at 3 bytes returns the original contents.

The shared workload calls Fino’s `@fino/fs.list`, Lune’s `@lune/fs.readDir` and Lute’s `@std/fs.listDirectory`. For each API, the fixture expects zero entries for `nested/empty`, errors for the regular file `binary.bin` and the missing directory `missing`, then zero entries for `nested/empty` on retry.

| Workload | Fino | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Read a file as bytes | `ctx.fs.read` preserves CRLF, NUL and non-UTF-8 bytes. A missing read raises. | `@lune/fs.readFile` passed the same cases. | `@std/fs.readFileToString` passed the same cases. |
| List immediate names and kinds | `@fino/fs.list` returns records with `name` and `kind`. | `readDir` returns names. The adapter calls `isFile` and `isDir` for kind. | `listDirectory` returns records with `name` and `type`, including `"dir"`. |
| Find regular `*.txt` files recursively | `fs.glob(ctx, root, "**/*.txt")` matched both top-level and nested files. | The adapter recurses with `readDir` and applies a suffix filter. | The adapter calls the iterator from `@std/fs.walk` directly and applies a suffix filter. A separate manual test with a generic `for` loop raised a yield-boundary error. |
| [Metadata](../crates/fino/examples/runtime-compat/workload.luau) for the three-byte `binary.bin` | `@fino/fs.metadata(ctx, path)` returns `kind = "file"` and `size = 3`. | `@lune/fs.metadata(path)` returns `exists = true`, `kind = "file"` and `size = 3`. | `@std/fs.metadata(path)` returns `type = "file"` and `size = 3`. |
| Directory metadata | `kind = "directory"`, no size | `exists = true`, `kind = "dir"`, no size | `type = "dir"`, numeric directory size |
| Missing path metadata | `nil` | `exists = false`, no kind or size | Raises |
| Create directory, write and replace a file, read byte size, remove | `@fino/fs.mkdir`, `write`, `metadata`, `remove_file`, and `rmdir` cover directory creation and removal, whole-file writes, file sizes, and file removal. [Filesystem operations](filesystem-operations.md) | Passed with `writeDir`, `writeFile`, `metadata`, `removeFile` and `removeDir`. | Passed with `createDirectory`, `writeStringToFile`, `metadata`, `remove` and `removeDirectory`. The probe also exercised `@lute/fs.stat`. |
| Copy a file | `@fino/fs.copy_file` supports staged copies with optional overwrite. | `copy` requires explicit overwrite. | `copy` overwrites the destination by default. |
| Move a file | `@fino/fs.move_file` provides a same-filesystem rename with optional overwrite. | `move` requires explicit overwrite for a destination that resolves to an existing entry. | The pinned `@std/fs` and `@lute/fs` lack a move or rename API. |
| Create and inspect a symlink | `@fino/fs.symlink` creates the link and `read_link` reads the stored target. | The pinned filesystem API has neither operation. | `@std/fs.symbolicLink` creates the link. The pinned filesystem namespaces lack a target-text reader. |
| Create a hard link | `@fino/fs.hard_link` creates a second name for a file. | The pinned filesystem API has no hard-link operation. | `@std/fs.link` creates a second name for a file. |

[Fino provider](../crates/fino/src/fs.rs) · [Lune fs definitions](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-fs/types.d.luau) · [Lute @std/fs](https://github.com/luau-lang/lute/blob/v1.0.0/lute/std/libs/fs.luau) · [Lute @lute/fs definitions](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/fs.luau)

The first Fino adapter exposes `readFile(path): string` and `readDir(path): {string}` under `@lune/fs`. Names and bytes come from the host's registered provider. The type fixture uses real disk input in the CLI and a virtual filesystem when embedded. [Resolver and grants](runtime-namespaces.md)

### Directory creation

The macOS arm64 fixture ran eight directory creation cases against each pinned release and checked the resulting tree. All three create a new leaf and preserve a file occupying the destination.

| Case | Fino `mkdir` | Lune 0.11.2 `writeDir` | Lute 1.0.0 `createDirectory` |
| --- | --- | --- | --- |
| Existing directory, default | Error | Success | Error |
| Missing parent, default | Error | Creates parents | Error |
| Missing parent, explicit parent creation | Creates parents | Creates parents with its default | Creates parents with `makeParents = true` |
| Existing directory, explicit parent creation | Success | Success with its default | Success with `makeParents = true` |
| Existing file, default | Error | Error | Error |
| Existing file, explicit parent creation | Error | Error with its default | Reports success with `makeParents = true`, leaving the file in place |
| File at a parent component | Error | Error | Error |

[Fino directory API](filesystem-operations.md#directory-creation) · [Shared fixture](../crates/fino/examples/runtime-compat/mkdir-workload.luau)

### Directory removal

On macOS arm64, all three runtimes removed an empty directory and a recursively targeted tree. All three raised for a file or missing path in the default mode, and preserved the target of a symlink inside a tree they removed. The fixture also checked these outcomes.

| Case | Fino `rmdir` | Lune 0.11.2 `removeDir` | Lute 1.0.0 `removeDirectory` |
| --- | --- | --- | --- |
| Nonempty directory, default | Error, contents preserved | Removes the directory and its contents | Error, contents preserved |
| Missing path or file, recursive | Error | Error with its default | Reports success, existing file preserved |
| Directory symlink, recursive | Error, link and target preserved | Removes the link and preserves its target | Error after removing contents from the target in this fixture |
| Directory symlink with trailing slash, recursive | Error, link and target preserved | Removes the target and leaves the link | Removes the target and leaves the link |
| Dangling symlink, recursive | Error, link preserved | Removes the link | Reports success and leaves the link |

Lune uses its default recursive behavior for every call. Lute's recursive cases use `{recursive = true}`. [Fino removal API](filesystem-operations.md#directory-removal) · [Shared fixture](../crates/fino/examples/runtime-compat/rmdir-workload.luau)

### File removal

Fino `remove_file`, Lune 0.11.2 `removeFile`, and Lute 1.0.0 `remove` agreed on eight cases on macOS 27 arm64. The verifier checked the entries left on disk and compared the file and directory target contents byte for byte.

| Cases | Result in all three runtimes |
| --- | --- |
| Regular file | Removed the file. |
| Missing path or directory | Raised an error. The directory and its contents survived. |
| Symlink to a file, directory, or missing target | Removed the link. Both existing targets were preserved, and the missing target stayed absent. |
| Symlink to a file or directory with a trailing slash | Raised an error. The links and both targets were preserved. macOS 15 differs for Lune and Lute, see below. |

Fino validates trailing separators before calling the OS. Lune and Lute leave them to the kernel. Linux and macOS 27 report an error. On macOS 15, removing a file link with a trailing slash deletes the file that the link names and keeps the link.

[Fino removal API](filesystem-operations.md#file-removal) · [Shared fixture](../crates/fino/examples/runtime-compat/remove-file-workload.luau)

### File copy

The macOS arm64 fixture compared 12 cases with Fino `copy_file`, Lune 0.11.2 `copy`, and Lute 1.0.0 `copy`. All three preserved binary bytes in a regular copy to a new path, followed a source symlink to a regular file, and raised for missing sources or dangling source links. It verified the destination entries and symlink targets on disk.

| Case | Fino | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Existing regular destination | Raises unless overwrite is enabled. | Raises unless overwrite is enabled. | Overwrites by default. |
| Destination link to a file | Raises even with overwrite. The link and target are preserved. | With overwrite, writes to the target and keeps the link. | Writes to the target and keeps the link. |
| Dangling destination link | Raises even with overwrite. The link remains dangling. | With overwrite, creates the missing target and keeps the link. | Creates the missing target and keeps the link. |
| Destination link to a directory | Raises and preserves the link and target. | Raises and preserves the link and target. | Raises and preserves the link and target. |
| Source link to a directory | Raises. | Copies the target directory tree to a new directory. | Raises. |
| Copy a file to itself | With overwrite, succeeds and preserves the bytes. | With overwrite, reports success and truncates the file in this fixture. | Reports success and preserves the bytes. |

[Fino copy API](filesystem-operations.md#file-copy) · [Shared fixture](../crates/fino/examples/runtime-compat/copy-file-workload.luau)

### Directory copy

The macOS arm64 verifier checks 16 cases with Fino `copy_dir`, Lune 0.11.2 `copy`, and Lute 1.0.0 `copy`. It compares binary bytes, empty directories, symlink text, and the rest of each fixture tree, including the symlink targets.

| Case | Fino | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Fresh destination | Copies the tree. | Copies the tree. | Raises for a directory source. |
| Existing file or directory | Raises and preserves the entry by default. With overwrite, atomically replaces the entire entry and removes destination-only files. | Raises by default. With overwrite, replaces the entire entry and removes destination-only files. | Raises. An existing directory survives. In the regular-file case the failed copy removed the destination. |
| Source link to a directory | Raises and preserves the link. | Copies the target tree. | Raises. |
| Destination link to a directory | With overwrite, replaces the symlink and preserves the target. | With overwrite, replaces the symlink and preserves the target. | Raises and preserves the link and target. |
| Dangling destination link | With overwrite, replaces the link. Its missing target remains absent. | Raises and keeps the link dangling. | Raises, removes the link, and leaves an empty file at its former target. |
| Symlinks inside the source | Copies the original link text, including for dangling links. | Copies the target file or directory. A dangling link raises. | Raises for the directory source. |
| Link inside an existing destination | With overwrite, replaces the existing directory and preserves the link's external target. | Same. | Raises and preserves the destination and link target. |
| Missing source while replacing an existing tree | Raises and preserves the previous tree. | Same. | Same. |
| Dangling link inside the source while replacing an existing tree | Copies the link into the new tree. | Raises and preserves the previous tree. | Raises and preserves the previous tree. |

[Fino copy API](filesystem-operations.md#directory-copy) · [Verifier](../crates/fino/examples/runtime-compat/verify.py) · [Lune copy declaration](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-fs/types.d.luau) · [Lute copy declaration](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/fs.luau)

### File move

On macOS arm64, Fino and Lune ran the same 15 same-filesystem cases and left matching results for regular files, self-moves with overwrite, existing regular destinations, and moves over destination symlinks with overwrite. The verifier checked both endpoint entries and the contents of every symlink target. Lune 0.11.2 also returned a cross-device error and preserved both endpoints in a separate two-volume run. Fino now falls back to a staged copy followed by source removal.

| Case | Fino | Lune 0.11.2 |
| --- | --- | --- |
| Source symlink to an existing file or directory | Moves the link itself and preserves its target. | Same. |
| Relative source symlink moved to another parent | Keeps the link text. The moved link is dangling in the fixture, and the original target survives. | Same. |
| Dangling source symlink | Moves the dangling link itself. | Raises and leaves the original link in place. |
| Dangling destination symlink without overwrite | Raises and leaves the source and link in place. | Replaces the link and leaves its missing target absent. |
| Move to the identical path without overwrite | Leaves the entry in place and succeeds. | Raises and leaves the entry in place. |
| Destination symlink with overwrite | Replaces the link and preserves its target, including directory targets. | Same. |

The Lute 1.0.0 probe checks that `move` and `rename` are absent in both filesystem namespaces. Current Lute docs describe `fs.move`, including a cross-filesystem copy-then-remove fallback. The stable comparison uses the pinned binary and its shipped API. [Fino move API](filesystem-operations.md#file-move) · [Shared fixture](../crates/fino/examples/runtime-compat/move-file-workload.luau) · [Current Lute docs](https://lute.luau.org/std/fs#move)

To reproduce the cross-volume fallback on a POSIX host, point the verifier at a writable mount on a different filesystem from the temporary directory. Use `--source-root` if the default temporary directory is on the same filesystem as that mount.

```sh
python3 crates/fino/examples/runtime-compat/verify-cross-volume-move.py \
  --fino ./target/debug/fino --destination-root /path/to/second-volume
```

The verifier uses temporary subdirectories and a 1 KiB process file-size limit to force a write error while staging a 128 KiB binary file. It verifies failed copies with an absent and an occupied destination, compares the surviving bytes and file identities, and retries with the limit lifted. It also checks that a cross-volume move of a relative symlink leaves both targets untouched. A separate macOS arm64 run used a readable, non-writable source directory to provoke a removal failure after publication. The CLI reported the post-publication failure and both entries retained the full source bytes. [Failure fixture](../crates/fino/examples/runtime-compat/verify-cross-volume-move.py)

### Symbolic links

On macOS arm64, Fino and Lute 1.0.0 ran ten creation cases. Both created links to absolute and relative file targets, a directory target, and a missing target. Both refused collisions with a regular file, a link, or a dangling link, as well as a missing parent or trailing slash on the new link path. The verifier checked target bytes and exact stored target text, including `.././file`. Fino rejected an empty target. Lute created a link with empty target text that did not resolve.

Fino's `read_link` returned the stored text for all four nonempty targets, including the dangling link. Lute's `type` followed existing targets and raised for a dangling link. Lune 0.11.2 had no creation or target-text API.

In the POSIX fixture, Fino's `metadata` returns `kind = "symlink"` with no size for both a link to a file and a dangling link. Lune and Lute follow the file link and report the target's ten bytes. For the dangling link, Lune returns `exists = false` with no kind or size and Lute raises. [Fino symlink API](filesystem-operations.md#symbolic-links) · [Shared fixture](../crates/fino/examples/runtime-compat/symlink-workload.luau) · [Lute symlink API](https://lute.luau.org/std/fs#symboliclink)

### Hard links

On macOS arm64, Fino and Lute 1.0.0 agreed on 11 creation cases. Both created a second name for a regular file, followed a source symlink, and rejected a dangling source link. Both rejected directories, missing sources or destination parents, occupied destinations (including dangling symlinks), and paths with trailing separators. The verifier checked that the names have the same file identity, that an in-place write is visible through both, and that removing one name leaves the other usable.

The Fino CLI and embedded tests also checked that replacing a name with `fs.write` starts a new file while the other hard link keeps the previous contents. A separate two-volume APFS check confirmed that Fino and Lute both return a cross-device error and preserve the source. Lune 0.11.2 exposes no hard-link creation operation in its filesystem library. [Fino hard-link API](filesystem-operations.md#hard-links) · [Shared fixture](../crates/fino/examples/runtime-compat/hard-link-workload.luau) · [Lute hard-link API](https://lute.luau.org/std/fs#link)

## Paths

On macOS arm64, `@fino/path.normalize` and Lute's `@std/path/posix.normalize` agreed on 13 inputs, including empty paths, redundant separators, Unicode, parents beyond a relative start or absolute root, and a path through a nonexistent parent. Fino returns a string directly. Lute returns a structured path that the fixture formats as a string. [Fino path operations](filesystem-operations.md#lexical-path-operations) · [Lute POSIX path source](https://github.com/luau-lang/lute/blob/v1.0.0/lute/std/libs/path/posix/init.luau)

Fino's basename and dirname use the host's filename and parent components. The fixture recorded these differences from Lute's POSIX split. Both runtimes returned the same basename and dirname for the other eight inputs.

| Input | Fino basename / dirname | Lute basename / dirname |
| --- | --- | --- |
| `.` | `nil` / `.` | `.` / `.` |
| `..` | `nil` / `.` | `..` / `.` |
| `a//b/` | `b` / `a` | `b` / `a/` |
| `a/../..` | `nil` / `a/..` | `..` / `a/..` |
| `a/.` | `a` / `.` | `.` / `a` |

A separate POSIX join probe compares both the raw join and its lexical normalization. Fino uses the absolute child as the result of joining either a relative or absolute base. Lute 1.0.0 raises on both joins. An empty child joined to `root/dir` produces `root/dir/` in Fino and `root/dir` in Lute. Both normalize to `root/dir`. Both preserve parent components and redundant separators in the raw join and simplify them during normalization. The fixture also covers relative and Unicode children. [Shared path workload](../crates/fino/examples/runtime-compat/path-workload.luau)

Lune 0.11.2 rejected the `@lune/path` import. Its `fs.readFile` read through `existing/../path-compat.txt` and failed on `missing/../path-compat.txt`. The lexical normalizers returned `path-compat.txt` for the latter string. [Shared path workload](../crates/fino/examples/runtime-compat/path-workload.luau) · [Lune filesystem source](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-fs/src/lib.rs)

## Terminal input

On macOS arm64, Fino, Lune 0.11.2 and Lute 1.0.0 copied the same 258-byte pipe input, including NUL, invalid UTF-8 and trailing CRLF. Fino’s `@fino/io.read(ctx, maxBytes)` accepts a caller-selected chunk size. A separate open-pipe fixture received a three-byte write immediately with a 4,096-byte request. Lune’s `@lune/stdio.readToEnd()` collects through EOF. Lute’s `@std/io.input()` returned the complete small pipe delivery and has no size parameter. [Fino example](../crates/fino/examples/stdio-bytes.luau) · [Lune probe](../crates/fino/examples/runtime-compat/lune-stdio-bytes.luau) · [Lute probe](../crates/fino/examples/runtime-compat/lute-stdio-bytes.luau)

## Subprocesses

Fino's native capture API is `@fino/process.run`. Lune callers can keep `@lune/process.exec` for default capture. To port Lute's `@std/process.run`, import `@fino/process`, pass `ctx` before `argv` and read the Fino status fields.

| Runtime and captured call | One-shot stdin | Exit 7 | SIGTERM | Missing executable |
| --- | --- | --- | --- | --- |
| Fino native [`@fino/process.run(ctx, argv, options?)`](../crates/fino/stdlib/process.luau) | `input` (byte string) echoed with `stdin_complete = true` | `success = false`, `status = 7` | `success = false`, `status = 143`, `signal = 15` | Raised |
| Fino adapter [`@lune/process.exec(program, args?, options?)`](../crates/fino/stdlib/lune-process.luau) | `stdio.stdin` (string or buffer) | `ok = false`, `code = 7` | `ok = true`, `code = 0` | Raised |
| Lune 0.11.2 [`@lune/process.exec(program, args?, options?)`](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-process/types.d.luau) | `stdio.stdin` (string or buffer) | `ok = false`, `code = 7` | `ok = true`, `code = 0` | Raised |
| Lute 1.0.0 [`@std/process.run(argv, options)`](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/process.luau) | Stdio mode only, no payload field | `ok = false`, `exitcode = 7` | `ok = false`, `exitcode = 0` | Raised |

Both `run` calls take the executable at `argv[1]`. For `exec`, pass `program` separately from the remaining `args`. The [Lute entry](../crates/fino/examples/runtime-compat/lute.luau) skips the script filename in `process.args[1]`.

On macOS arm64, the [pinned harness](../crates/fino/examples/runtime-compat/verify.py) checked the same [exit 7 case](../crates/fino/examples/runtime-compat/workload.luau#L68) across all four calls. Separate `stdout` and `stderr` byte strings matched exactly. The [Python child](../crates/fino/examples/runtime-compat/child.py) received `"two words"`, `"--flag"` and `""`, used the requested `cwd` and saw a string override, an inherited variable, and a variable set to an empty string. Native Fino also removed a variable with `env = { FINO_COMPAT_DROP = false }`. The other capture APIs declare string-valued environment maps, and their capture runs retained the omitted variable. A later child without the overlay saw the original environment values in each of the four cases.

The native [Fino](../crates/fino/examples/runtime-compat/fino.luau) and [Lute](../crates/fino/examples/runtime-compat/lute.luau) fixtures check a missing executable and a self-terminating child with default capture. The SIGTERM case runs on POSIX hosts.

Both `exec` implementations ran the same [strict seven-case fixture](../crates/fino/examples/runtime-compat/lune-process-exec-workload.luau). It also checked binary input echoed on `stdout`, reversed bytes on `stderr`, explicit `stdio = "default"` and empty streams on SIGTERM. The pinned comparison covers default capture. Fino's native process namespace adds live handles and deadlines.

The adapter delegates to `ctx.process.run`. Fino's CLI grants access through the standard Unix provider. Embedded hosts can [grant their own provider](runtime-namespaces.md#captured-lune-processes) on other platforms. [Adapter tests](../crates/fino/tests/lune_process.rs) cover strict CLI checks and execution, a host-supplied `run` and rejection of source and bytecode bundles without the target VM grant.

- **Live children.** Fino's scoped [`@fino/process.spawn`](../crates/fino/examples/runtime-compat/fino.luau) and Lune's [`@lune/process.create`](../crates/fino/examples/runtime-compat/lune.luau) read `ready`, replied, closed stdin, read the echo through EOF and collected a successful exit. Lute's `run` returns a completed result.
- **Deadlines.** Fino's native `run` raised a timeout with `timeout = 0.1`. A [separate Unix test](../crates/fino/tests/unix_process.rs#L592) verifies child reaping. Neither pinned upstream capture call has a deadline option. Lune exposes `kill` on its live `create` handle.

## Scheduler and loopback HTTP

On macOS arm64, all three runtimes passed the [shared scheduler workload](../crates/fino/examples/runtime-compat/scheduler-workload.luau). Here `f` is a callback and `s` is a delay in seconds. In the [Fino entry](../crates/fino/examples/runtime-compat/fino-scheduler.luau), `task.scope(ctx, body)` supplies `scope` to `body`.

| Operation | Lune 0.11.2 [`@lune/task`](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-task/types.d.luau) | Lute 1.0.0 [`@std/task`](https://github.com/luau-lang/lute/blob/v1.0.0/lute/std/libs/task.luau) | Fino [`@fino/task`](../crates/fino/stdlib/task-types.luau) |
| --- | --- | --- | --- |
| Spawn | `task.spawn(f)` | `task.spawn(f)` | `scope.spawn(f)` |
| Defer | `task.defer(f)` | `task.defer(f)` | `scope.defer(f)` |
| Delay | `local t = task.delay(s, f)` | `local t = coroutine.create(f)` then `task.delay(s, t)` | `local h = scope.delay(s, f)` |
| Wait | `task.wait(0.12)` | `task.wait(0.12)` | `scope.wait(0.12)` |
| Cancel a pending timer | `task.cancel(t)` | `task.cancel(t)` | `assert(h.cancel())` |

`spawn` ran its callback before returning. `defer` and the 0.01 s `delay` returned before their callbacks ran. By the end of `wait`, both had run and the cancelled 0.02 s timer had not. The workload checks `elapsed >= 0.12` using the seconds reported by `wait`.

Both upstream APIs declare `thread` results for `spawn`, `defer` and `delay`. The [Lune entry](../crates/fino/examples/runtime-compat/lune-scheduler.luau) cancels the thread returned by `delay`. In a separate macOS arm64 probe, Lute's `delay` returned a function with either a callback or a coroutine. The [Lute entry](../crates/fino/examples/runtime-compat/lute-scheduler.luau) treats that result as unusable for cancellation and keeps the coroutine passed to `delay`. Lute's `task.cancel` calls `coroutine.close` on that thread.

Fino's `spawn`, `defer` and `delay` each return a [task handle](task-scheduler.md). In the [separate scope fixture](../crates/fino/examples/task-scope.luau), `h.cancel()` on one timer returns `true` then `false`. `scope.cancel()` cancels a sleeping task and a pending timer. The first scope returns `"cancelled"` and the second returns `"completed"` in the [same VM](../crates/fino/tests/task_scheduler.rs).

| Probe | Lune 0.11.2 | Lute 1.0.0 | Fino |
| --- | --- | --- | --- |
| Exchange a binary POST through a loopback listener | `@lune/net.serve` and `request` preserved the headers and bytes, returned 202 and 404 as data, and shut down. On this pin a port-zero handle reported port zero, so the harness passes a selected ephemeral port. | `@lute/net/server.serve` reports the assigned port and `@std/net.request` passed the same workload. The fixture closes the handle and verifies that the process exits. | `@fino/http` streamed a typed binary response to a POST, preserved duplicate headers, and closed the listener. [HTTP fixture](http.md) |

The verifier runs HTTP in separate processes and reports its result even if the scheduler probe fails. Lune and Lute share the buffered workload, and Fino runs its streaming loopback fixture. Fino's HTTP integration tests also exercise deadline and cancellation against an independent peer. Cross-runtime streaming, deadline, and cancellation comparisons remain open. [Upstream HTTP workload](../crates/fino/examples/runtime-compat/http-workload.luau) · [Fino HTTP tests](../crates/fino/tests/http_loopback.rs)

### Repeated headers on a finite HTTP response

The [verifier](../crates/fino/examples/runtime-compat/verify.py) serves one complete `GET /response` per client after the [truncation probe](#truncated-http-response-and-recovery). It sends HTTP 202, separate `x-part` fields with values `one` and `two` in that order, and seven bytes (`http\0\255\n` in Luau). The [shared workload](../crates/fino/examples/runtime-compat/http-workload.luau) checks the status and exact bytes, including NUL and invalid UTF-8.

| Client | Status and body | Observed `x-part` projection |
| --- | --- | --- |
| [Fino](../crates/fino/examples/runtime-compat/fino-http-response.luau) | `status` and `read(3)` through EOF inside the task scope | Two entries in the typed `headers` array, `one` then `two` |
| [Lune 0.11.2](../crates/fino/examples/runtime-compat/lune-http-response.luau) | Legacy `statusCode` and `body` | `headers["x-part"]` is the string `"one"` |
| [Lute 1.0.0](../crates/fino/examples/runtime-compat/lute-http-response.luau) | `status` and `body` | `headers["x-part"]` is the string `"one, two"` |

These results were verified on macOS arm64.

### Truncated HTTP response and recovery

Each script first requests `GET /response/truncated` from the shared IPv4 loopback peer. It returns HTTP 202 and advertises a seven-byte body, then closes after sending the six-byte prefix `http\0\255`. On macOS arm64, Fino receives that exact prefix and its next read raises. The buffered Lune 0.11.2 and Lute 1.0.0 requests raise before returning a response. All three then request `GET /response` in the same VM and check its seven exact bytes and repeated headers. The verifier checks the request order and bytes sent.

### HTTP redirects

On macOS arm64, Fino, Lune 0.11.2, and Lute 1.0.0 resolved `localhost.` and followed the same two-hop absolute redirect chain on a shared IPv4 loopback server. The trailing dot exercises Fino's system resolver. When the system cannot resolve that name to the expected loopback addresses, the verifier reports that the hostname probe was skipped and runs the redirect comparison with a numeric URL. A separate Fino fixture holds a lookup past the task deadline, verifies that the late address is ignored, and follows a verified HTTPS redirect in the same VM. [Fino hostname resolution](http.md#hostname-resolution)

The shared probe obtained these results.

| Probe | Fino with `max_redirects = 2` | Lune 0.11.2 | Lute 1.0.0 |
| --- | --- | --- | --- |
| Relative then absolute `Location` | Reached the final response with `./middle` and `middle`. | Returned 302 for `./middle` and raised for `middle`. | Reached the final response with either spelling. |
| Self-redirect loop | Raised after three requests, including the initial request. | Raised after eleven requests, including the initial request. | Continued until the fixture returned 508 on request 25. |

Fino's default returns the first response. The opt-in limit applies within one task scope and permits only same-origin hops. A separate Fino test checks request method and body handling, connection cleanup, and a deadline on a later hop. [Shared redirect workload](../crates/fino/examples/runtime-compat/http-redirect-workload.luau) · [Fino redirect contract](http.md#redirects)

### HTTPS certificate trust

On macOS arm64, Fino rejected an untrusted private CA and a certificate whose name did not match the URL. With the local CA supplied explicitly, the CLI used a DNS SAN over TLS 1.3 and an embedded Rust host used an IP SAN over TLS 1.2. Both ran the same strict Luau script through a relative HTTPS redirect and streamed the final bytes. A deadline closed a stalled TLS handshake.

Lune 0.11.2 and Lute 1.0.0 both rejected the private CA in a separate loopback probe on this Mac. Neither pinned binary accepted that CA when launched with `SSL_CERT_FILE` and `CURL_CA_BUNDLE` set to the test CA. Fino exposes its own host-supplied PEM option for that case. [HTTPS fixture and trust policy](http.md#https-trust)

### WebSockets

On macOS arm64, Lune 0.11.2 used `@lune/net.socket` and Lute 1.0.0 used callbacks from `@lute/net/client.websocket` to connect to the same Fino listener. Both clients received the original text and binary bytes. Lune returned both payloads as strings. Lute returned text as a string and binary data as a buffer. Fino returns the payload string and a message type for both frame kinds. [Compatibility fixtures](../crates/fino/examples/runtime-compat/verify.py) · [Lune API](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-net/types.d.luau) · [Lute API](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/net/client.luau)

The shared Fino peer expects UTF-8 text, binary data containing NUL and `0xff`, empty text, and empty binary in that order. It checks each message's kind and bytes before echoing it. For the two empty echoes, Lune's `next()` must return `""` twice, followed by `nil` on close. Lute's `onmessage` must deliver an empty string and a zero-length buffer. The Lute client bounds its wait for the final echo and `onclose`.

Fino also exercised empty messages, explicit close, deadlines during a handshake and a read, and scope cancellation. Independent peers observed the TCP disconnect before a follow-up request in the same VM and confirmed that a cancelled listener released its port. [Fino WebSocket tests](../crates/fino/tests/websocket_loopback.rs) · [WebSocket API](http.md#websockets)

Fino's secure WebSocket client shares the HTTP resolver and certificate roots. A local TLS peer echoed text and binary frames from the same strict script in the CLI and a Rust host. The CLI tested a DNS name over TLS 1.3, and the host tested an IP subject alternative name over TLS 1.2. The fixtures distinguish certificate failures from a rejected upgrade and confirm deadline cleanup during a stalled TLS handshake. [Secure WebSocket tests](../crates/fino/tests/websocket_loopback/wss.rs)

In a separate macOS arm64 probe, all three clients rejected a private CA under their default trust settings. Fino reached the upgrade with `FINO_HTTP_CA_FILE` and `wss://localhost.`, preserving the URL authority and sending `localhost` as the TLS server name. Lune 0.11.2 and Lute 1.0.0 rejected the same certificate when launched with `SSL_CERT_FILE` and `CURL_CA_BUNDLE` set to the CA file. [Fino trust settings](http.md#https-trust)

### Server-Sent Events

In the macOS arm64 [loopback verifier](../crates/fino/examples/runtime-compat/verify.py), the peer flushes a CRLF-delimited event and waits up to two seconds for `GET /ack` before sending `data: second\n\n`. Fino’s typed `@fino/sse` reader must ignore the comment, join the two data lines as `first\nλ🧪`, and report event type `update`, ID `7` and a retry interval of 125 ms before acknowledging. The second event defaults to `message` with data `second`. The ID and retry interval persist through EOF.

Lune 0.11.2’s `@lune/net.request` and Lute 1.0.0’s `@std/net.request` return after the complete response body. Both entries check HTTP 200 and compare the full UTF-8 body byte for byte, including the comment and line endings, before sending the ACK. Fino’s separate [CLI and Rust fixture](../crates/fino/examples/sse-loopback.luau) covers split UTF-8 and newlines, cancellation and deadline cleanup, and a follow-up stream in the same VM. [SSE API](http.md#server-sent-events)

The checksum service streams typed JSON over the same HTTP provider. On macOS arm64, the Fino CLI client read two live checksums, cancelled its watch and read a fresh snapshot through EOF. Pinned Lune 0.11.2 and Lute 1.0.0 read the finite snapshot and validated its fields with the same Luau module. All three clients matched the byte count and Python SHA-256 of a file containing NUL and invalid UTF-8. Lune sent an absolute-form HTTP request target, so the service also accepts its own loopback URL in the request line. [Run the service and client](http.md#run-a-streaming-checksum-service) · [Lune client](../crates/fino/examples/runtime-compat/lune-checksum-snapshot.luau) · [Lute client](../crates/fino/examples/runtime-compat/lute-checksum-snapshot.luau)

### TCP streams

On macOS arm64, Fino and Lune 0.11.2 echoed the same binary payload over TCP using both the numeric address `127.0.0.1` and the DNS name `localhost.`. Fino’s injected resolver tests also exercise address fallback and prevent late DNS results from connecting after a timeout or cancellation. Fino half-closed its write side before receiving the reply. Lune exposes `net.tcp.connect`, stream addresses, `read`, `write` and `close`. The pinned probe found no write-half-close method or TCP listener. Lute 1.0.0 exposed no raw TCP API in the probed `@std/net`, `@lute/net/client` and `@lute/net/server` surfaces. [Fino TCP API](tcp.md) · [Compatibility fixtures](../crates/fino/examples/runtime-compat/verify.py) · [Lune TCP API](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-net/types.d.luau) · [Lute network definitions](https://github.com/luau-lang/lute/tree/v1.0.0/definitions/net)

On macOS arm64, Fino and Lune 0.11.2 rejected a fresh private CA under their bundled trust. Lune's raw TCP client also rejected it with `SSL_CERT_FILE` and `CURL_CA_BUNDLE` set. Fino accepted the same CA via `FINO_TCP_CA_FILE` and echoed binary data after a TLS write half-close. The pinned Lute 1.0.0 probe reported no raw TCP API. Fino's Rust host tests also verified IP SAN matching and an exhausted handshake deadline followed by a new stream in the same VM. [Fino TLS API](tcp.md#verified-tls) · [Lune trust implementation](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-net/src/client/rustls.rs) · [Loopback tests](../crates/fino/tests/tcp_tls.rs)

```sh
FINO_COMPAT_LUNE=/path/to/lune FINO_COMPAT_LUTE=/path/to/lute \
  cargo test --locked -p fino --test tcp_tls pinned_tcp_tls_private_ca -- --ignored
```

The pinned Lune 0.11.2 TCP client accepted IPv4 TTL values 1, 64, and 255 on macOS arm64. Its IPv4 probe also accepted zero, the numeric string `"42"`, and `4294967295`. It rejected 256 and every explicit TTL on the IPv6 loopback peer. Fino accepts numeric integers from 1 through 255 on both address families. Its tests read the OS setting back for IPv4 and IPv6, compare omission against the OS default, and verify the setting after a TLS handshake. [TTL API](tcp.md#socket-ttl) · [Lune implementation](https://github.com/lune-org/lune/blob/v0.11.2/crates/lune-std-net/src/client/mod.rs#L38-L48) · [Pinned probe](../crates/fino/examples/runtime-compat/lune-tcp-ttl.luau)

## Project migration fixtures

These opt-in project fixtures were verified on macOS arm64. See the
[release pins](#release-pins) and [platform matrix](runtime-qualification.md)
for the broader runtime qualification.

### NetRay compiler migration

The [NetRay verifier](../crates/fino/examples/runtime-compat/netray/README.md)
compares generated files byte for byte against the original CLI on Lune 0.11.2
running `compile Benchmark/RemoteScope.idl --out-dir <dir> --scope Research`.
The schema overrides `Research` with `Foo`. Both Fino callers cap schema reads
at 4,096 bytes.

| Fixture | Fino path | Verified result |
| --- | --- | --- |
| NetRay direct CLI (#154) | The verifier adds a script marker to a copy of `cli/netray.luau` and replaces three Lune imports with [cli-host.luau](../crates/fino/examples/runtime-compat/netray/cli-host.luau). | All five files match, including `CompileInfo.txt` with `RemoteScope = "Foo"`. |
| NetRay thin caller | [compile.luau](../crates/fino/examples/runtime-compat/netray/compile.luau) runs directly. Its relocated source and bytecode bundles run without the staged project or Lune on `PATH`. | Each mode matches four files (`Server.luau`, `Client.luau`, `Types.luau`, `Schema.idl`) and omits `CompileInfo.txt`. Missing input fails before output directory creation. |
| [NetRay Rust host (#156)](../crates/fino/examples/runtime-compat/netray/README.md#optional-rust-exit-qualification) | Optional `--exit-host` checks `compile Benchmark/RemoteScope.idl --wut` (status 1) and `compile --help` (status 0). | Status and exact stdout/stderr bytes match Lune. The fixture checks task scope cleanup, same-VM reuse and the Rust guard’s `Drop`. |

Running the original NetRay CLI on Fino stops at `@lune/stdio`. The
adapted fixture qualifies the specified compile, help and error paths.
The Rust host handles exit status through a private adapter.

### Moontrace tile call

[The Moontrace fixture](../crates/fino/examples/runtime-compat/moontrace/README.md)
uses a synthetic pixel. The `embed_moontrace` example copies named fields
between two Rust-owned VMs. The caller verifies one reply, 12 RGB bytes,
nested counters and isolation of the worker’s mutation.

The [optional Lute reference](../crates/fino/examples/runtime-compat/moontrace/README.md#optional-lute-reference)
runs the same caller and worker on Lute `1.0.1-nightly.20260424`. The Lute
entry uses `@lute/vm`. In Fino, the Rust example supplies the callable boundary.

## First compatibility choices

- **`@lune/*`.** The first adapters cover read-only filesystem access and captured `process.exec`. They reuse Fino providers so the caller decides what access is available. Lune's filesystem crate exposes an mlua table and uses an async runtime for I/O. Its source is MPL-2.0. The Fino adapters use the public API shape and call existing Fino code. [Lune filesystem source](https://github.com/lune-org/lune/tree/v0.11.2/crates/lune-std-fs) · [Lune license](https://github.com/lune-org/lune/blob/v0.11.2/LICENSE.txt)
- **`@std/*`.** Keep whole-file read, directory listing, path formatting and captured process fixtures as the first candidates. Consider Lute's MIT-licensed Luau path implementation for its typed POSIX and Windows path values. Its filesystem and task modules call native APIs, so reuse would require compatible providers beneath them. Preserve the MIT notice if copying source. [Path implementation](https://github.com/luau-lang/lute/tree/v1.0.0/lute/std/libs/path) · [Lute license](https://github.com/luau-lang/lute/blob/v1.0.0/LICENSE)
- **`@lute/*`.** The [mutation fixture](../crates/fino/examples/runtime-compat/lute.luau) compares file sizes from `@lute/fs.stat` and `@std/fs.metadata`. Use `@lute/net/server` for the first listener. File and server handles also need an owner, explicit disposal and cancellation rules before granting them to scripts. Use these fixtures to guide the design with the caller's provider and lifecycle as the boundary. [Lute stat and handles](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/fs.luau) · [Lute listener contract](https://github.com/luau-lang/lute/blob/v1.0.0/definitions/net/server.luau)
