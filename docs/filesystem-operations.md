# Filesystem operations

The disk-backed `@fino/fs` provider supports whole-file byte writes and metadata from the CLI and a caller-owned Rust VM.

<!-- sample: wrap=ctx -->

```luau
local fs = require("@fino/fs")

fs.write(ctx, "report.bin", string.char(0, 255, 10))
local info = assert(fs.metadata(ctx, "report.bin"))
assert(info.kind == "file" and info.size == 3)
```

- `fs.write(ctx, path, contents)` creates or replaces a regular file in an existing directory. It rejects read-only destinations, directories, and final symlinks detected at lookup. The disk provider stages the bytes in a sibling `.fino-write-*` file and publishes the complete file by rename. Watchers may see the staging file. The durability of a recent write across a crash follows the host filesystem's buffering and sync policy.
- On Unix, new files use ordinary file permissions filtered by the umask. Replacement installs a new inode and copies the previous file's basic read, write, and execute bits. Existing open handles and hard links keep referring to the old file, where its special mode bits, extended attributes, and ACLs remain. The host filesystem sets the new file's ownership and inherited attributes. On Windows, replacement follows the destination's sharing rules.
- `fs.metadata(ctx, path)` returns `nil` for a missing path and raises for other filesystem errors. The result has `kind` and `readonly`, `size` in bytes for a regular file, and `modified` in seconds since the Unix epoch when the filesystem supplies a modification time. Metadata describes a final symlink itself, including a dangling link. On Unix, `mode` contains the nine owner, group, and other permission bits, and `readonly` means every file write bit is clear. Windows and hosts without mode information omit `mode`.

Use `fino::disk_filesystem(&lua)` for the disk provider. An embedding host can supply the same `write(path, contents)` and `metadata(path)` functions on its own `ctx.fs` table. The read-only provider callback and Lune filesystem compatibility API keep their existing contracts. [Provider types](../crates/fino/stdlib/fs-types.luau) · [Rust and CLI tests](../crates/fino/tests/filesystem_write.rs)

<!-- sample: checkout -->

```sh
demo=$(mktemp -d)
cargo run --locked -p fino -- crates/fino/examples/fs-write.luau "$demo/report.bin"
```

The script expects a new path. It replaces its initial file with a three-byte binary payload and prints `file 3 bytes`. The integration test runs the same script from the CLI and from Rust with disk and virtual providers. [Runnable script](../crates/fino/examples/fs-write.luau)

## Creating a file with a mode

<!-- sample: files="app.log" -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local gzip = require("@fino/gzip")
local host = require("@fino/host")
local ctx = host.arguments(...)

local info = assert(fs.metadata(ctx, "app.log"))
assert(info.kind == "file", "expected a regular source file")
local mode = assert(info.mode, "expected Unix mode")
fs.write_new(ctx, "app.log.gz", gzip.compress(fs.read(ctx, "app.log")), mode)
```

`fs.write_new(ctx, path, contents, mode)` publishes a complete new regular file in an existing directory. The mode is an integer from 0 through 511. For example, `0x180` requests owner read and write (0600). An existing entry raises an error, including a final or dangling symlink. If two writers race, at most one publishes at that path.

On Linux and macOS the provider supplies the mode when opening a staging file in the destination directory. The kernel can restrict it through umask or, on Linux, the POSIX default ACL. Before writing any bytes, the provider verifies the opened file's permission bits and on macOS also requires that its extended ACL is absent or empty. Other disk platforms raise an unsupported error before creation. [Linux creation permissions](https://www.man7.org/linux/man-pages/man2/open.2.html), [macOS filesystem security](https://developer.apple.com/library/archive/documentation/OpenSource/Conceptual/ShellScripting/ShellScriptSecurity.html)

Use a trusted destination parent and a filesystem that enforces the documented mode and ACL rules. The OS resolves earlier path components normally. The example checks the source type and assumes the source path and its permissions stay stable between the metadata lookup and the read. The contract covers data written by the operation and initial permissions, with durability subject to the host filesystem. Embedders can supply the separate `ctx.fs.write_new(path, contents, mode)` provider capability. [CLI and embedding tests](../crates/fino/tests/filesystem_mode.rs)

## Option tables

On disk, `mkdir` accepts `parents`, `rmdir` accepts `recursive`, and `copy_file`, `copy_dir`, and `move_file` accept `overwrite`. Each option is a boolean that defaults to `false`. The disk provider rejects any other key before changing the filesystem, even when the table also contains the documented option. `fino check` reports the same keys in a table literal. [Checked options](check-diagnostics.md#option-keys-and-module-functions)

## Bounded binary reads

`fs.read_bounded(ctx, path, maxBytes)` returns all bytes through the first EOF as a Luau string, including NUL and invalid UTF-8. An input exactly at the effective limit succeeds. A larger input raises an error and yields no partial result. Zero accepts an empty input. The disk provider requires a UTF-8 path and a non-negative, exactly representable integer limit up to `2^53 - 1`. The effective limit is the smaller of that value and Luau’s 1 GiB string ceiling. When the caller allows more than 1 GiB, overflow identifies the VM ceiling.

The provider opens the path once and checks the bytes as it reads them. It probes up to one extra byte to detect overflow, even when the source grows or has no known length. It requests up to 32 KiB per read and grows its collection buffer on demand up to the effective limit. Returning a successful Luau string also copies the collected bytes into the VM. A synchronous underlying open or read can block. The provider checks cancellation between reads.

<!-- sample: wrap=ctx files="artifact.bin" -->

```luau
local fs = require("@fino/fs")
local bytes = fs.read_bounded(ctx, "artifact.bin", 16 * 1024 * 1024)
```

An embedded host can install `fino::disk_filesystem(&lua)` or supply `ctx.fs.read_bounded(path, maxBytes)` under the narrow `fs-types.BoundedReadContext`. A custom implementation must enforce the cap while obtaining the bytes. For a Rust-backed source, install the callback returned by `fino::bounded_file_reader(&lua, open)`. Its opener returns an `io::Read` positioned at the start of the source. It can open a file, a streaming reader, or a cursor over bytes already owned by the host. [Provider and growth tests](../crates/fino/tests/filesystem_read_bounded.rs)

## File copy

<!-- sample: wrap=ctx files="report.csv,archive/" -->

```luau
local fs = require("@fino/fs")

fs.copy_file(ctx, "report.csv", "archive/report.csv")
fs.copy_file(ctx, "report.csv", "archive/report.csv", {overwrite = true})
```

`fs.copy_file(ctx, source, destination, options?)` copies the bytes of a regular file. A source symlink is resolved to its target, which must be an existing regular file. The destination parent must exist. Existing destinations raise by default. Set `overwrite = true` to replace a writable regular file. A final destination symlink found during lookup raises, even with overwrite enabled. The OS resolves earlier path components normally.

The disk provider stages the copy in a sibling file and publishes the completed file. Overwrite replaces the destination entry, so publication never writes through a final symlink and self-copy with overwrite preserves the bytes. On Unix the copy uses the source's basic read, write, and execute bits. Durability across a crash follows the filesystem's buffering and sync policy. The provider checks for interruption before starting the synchronous copy. Embedded callers can use the disk provider or supply the narrow `CopyFileContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_copy_file.rs)

## Directory copy

<!-- sample: wrap=ctx files="report/" -->

```luau
local fs = require("@fino/fs")
fs.copy_dir(ctx, "report", "archive/report")
fs.copy_dir(ctx, "report", "archive/report", {overwrite = true})
```

`fs.copy_dir(ctx, source, destination, options?)` recursively copies a directory. Both paths must name an entry without trailing separators, and the destination parent must exist. Existing destinations raise by default. Set `overwrite = true` to replace the destination entry, including a symlink. Its target is left alone. The source must be an actual directory. The disk provider rejects a destination inside the source, the source itself, or an ancestor of the source. Inside the tree, empty directories and binary files are copied, and symlinks retain their original target text, including dangling and cyclic links. Relative links are interpreted from their new location.

The disk provider copies into a temporary sibling directory. Publication uses an exclusive rename for a fresh destination or an atomic exchange for a replacement. Fino checks the previous tree for mounted and inaccessible directories before exchanging it. If copying, validation, or the exchange fails before publication, the previous destination is preserved. After an exchange, Fino removes the displaced entry, including read-only directories the caller owns and can traverse. Cleanup refuses to enter a mount. A cleanup error says publication succeeded and gives the staging path where remnants may still exist. Source directory handles keep the traversal from following a symlink substituted for a directory. The provider reads the live tree, so edits during a copy can affect the result or cause the copy to fail. Fino checks for deadlines and interruption during staging and after validation, immediately before publication.

Copies preserve the owner, group, and other permission bits for regular files and directories. Copies get new timestamps and separate files for hard-linked inputs. Extended attributes and ACLs are outside this operation's metadata contract.

The disk provider supports macOS, Linux, and Android. It requires native exclusive rename and, for replacements, native exchange support from the filesystem. A Rust host can supply its own `ctx.fs.copy_dir(source, destination, options?)` function on any platform. [Compatibility results](runtime-compatibility.md#directory-copy)

## File move

<!-- sample: wrap=ctx files="draft.csv,reports/" -->

```luau
local fs = require("@fino/fs")

fs.move_file(ctx, "draft.csv", "reports/draft.csv")
fs.move_file(ctx, "report.csv", "reports/final.csv", {overwrite = true})
```

`fs.move_file(ctx, source, destination, options?)` moves a regular file or symlink. Both paths must end in an entry name and the destination parent must exist. The default uses an exclusive rename, so an entry created concurrently at the destination is preserved. Set `overwrite = true` to replace a destination entry subject to the host's rename rules. With identical source and destination strings, the disk provider checks the source and returns without renaming it. The source type is checked at lookup. A real directory at either endpoint is outside the file move contract.

A final source symlink moves with its original link text, including when its target is absent. Moving a relative symlink to another parent can change where it resolves. Overwriting a final destination symlink replaces the link itself and preserves its target. An existing dangling destination link also blocks moves without overwrite. The OS resolves earlier path components normally.

When native rename reports a cross-device error, Fino copies into a temporary directory on the destination filesystem. For a regular file it copies the bytes and, on Unix, the basic permission bits, then syncs the staged file. It publishes the completed entry with a rename and syncs the destination parent on Unix before removing the source. The Unix sync requires read access to the destination parent. A failed copy leaves the original source and any existing destination intact. If a later sync or source removal fails, Fino reports that the destination was published and keeps it. Cross-filesystem moves have separate publication and removal steps. Source-change checks are best-effort. Coordinate changes to either path while a move is in progress.

The default requires filesystem support for exclusive rename. Fino uses the host APIs for this on Apple platforms, Linux, Android, and Windows. Native Windows behavior remains to be qualified, including long paths without an explicit Win32 extended-length prefix. Windows symlink moves across volumes require permission to create a symlink on the destination volume. Windows junctions and other non-symlink reparse entries raise on the cross-volume path. An embedded host can implement the narrow `MoveFileContext` using its own provider. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_move_file.rs) · [Cross-volume fixture](../crates/fino/examples/runtime-compat/verify-cross-volume-move.py)

## Symbolic links

<!-- sample: wrap=ctx files="links/" -->

```luau
local fs = require("@fino/fs")

fs.symlink(ctx, "../reports", "links/reports", "directory")
assert(fs.read_link(ctx, "links/reports") == "../reports")
```

`fs.symlink(ctx, target, link, targetKind?)` creates a new symbolic link. The target can be absolute, relative to the link's parent, or missing. Fino passes the target text to the OS without resolving it. The target must be non-empty UTF-8 and the link's parent must exist. An existing entry, including a dangling link, blocks creation. The optional kind is `"file"` by default or `"directory"`. Windows uses it even for a missing target and requires permission to create symlinks. On Unix the same native link type represents files and directories.

`fs.read_link(ctx, path)` returns the UTF-8 target string reported by the operating system, including for dangling links. A missing path, a non-link entry, or a non-UTF-8 target raises. The disk provider rejects trailing separators on the link path for both operations. The POSIX fixture checks exact target spelling. Native Windows spelling and link resolution remain to be qualified. Embedded callers can provide the two operations independently through `SymlinkContext` and `ReadLinkContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_symlinks.rs)

## Hard links

<!-- sample: wrap=ctx -->

```luau
local fs = require("@fino/fs")

fs.hard_link(ctx, "reports/final.csv", "archive/final.csv")
```

`fs.hard_link(ctx, source, link)` creates a new name for an existing file on the same filesystem. The new name's parent must exist. A source symlink is followed to its target. Directories, missing sources, dangling source links, and existing destinations raise. An existing destination symlink blocks creation even if its target is missing. Cross-filesystem linking raises.

Both names refer to the same file. In-place writes are visible through either name, and removing one name leaves the other in place. Fino's `fs.write` publishes a replacement file by rename, so the other hard links keep referring to the previous file. On Windows, Fino uses the native hard-link operation. Native Windows behavior remains to be qualified. Embedders can supply the narrow `HardLinkContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_hard_links.rs) · [Windows symlink rules](https://learn.microsoft.com/en-us/windows/win32/fileio/symbolic-link-effects-on-file-systems-functions#createhardlink-and-createhardlinktransacted)

## File removal

<!-- sample: wrap=ctx files="reports/,reports/draft.csv" -->

```luau
local fs = require("@fino/fs")

fs.remove_file(ctx, "reports/draft.csv")
```

`fs.remove_file(ctx, path)` removes one filesystem entry using the platform's file-delete operation. It returns no value and raises on a missing entry or a directory. Pass a non-empty UTF-8 path ending in an entry name. The disk provider raises on trailing separators instead of trimming them.

On Unix, removing a final symlink unlinks the symlink itself for file targets, directory targets, and missing targets. The OS resolves earlier path components normally. Windows uses the native file-delete operation. Windows directory symlinks require directory deletion at the OS level, and native Windows behavior remains to be qualified. [Rust file removal](https://doc.rust-lang.org/std/fs/fn.remove_file.html) · [Windows symlink rules](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-createsymboliclinkw#remarks) · [Pinned comparison](runtime-compatibility.md#file-removal)

The CLI supplies the disk provider. Embedded callers can use `fino::disk_filesystem(&lua)` or supply `ctx.fs.remove_file(path)` through the narrow `RemoveFileContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_remove_file.rs)

## Lexical path operations

`@fino/path` works on UTF-8 strings using the host OS's path rules. These operations use path components and require no filesystem access.

<!-- sample: wrap=ctx -->

```luau
local path = require("@fino/path")

local report = path.normalize(ctx, "reports/./draft/../final.csv")
local name = path.basename(ctx, report) -- "final.csv"
local parent = path.dirname(ctx, report) -- "reports"
```

- `normalize(ctx, value)` removes redundant separators and `.`, folds a name followed by `..`, keeps unmatched `..` in a relative path, and stops at the root of a rooted path. An empty relative result becomes `.`. On Windows it keeps verbatim and device paths as supplied.
- `basename(ctx, value)` returns the OS filename component, or `nil` for roots, empty inputs, `.`, and paths whose final component is `..`.
- `dirname(ctx, value)` returns the OS parent path. A root remains a root, and an empty relative parent becomes `.`. This preserves interior `..` components unless the caller normalizes the path first. On POSIX, component lookup skips a trailing `/.`, so `basename(ctx, "a/.")` gives `a` and `dirname(ctx, "a/.")` gives `.`.

The CLI supplies these functions in `ctx.path`. A caller-owned VM can use `fino::native_paths(&lua)` or implement just the operations it calls. The existing `path-types.Context` still describes a join-only provider. Each new wrapper has its own context type, and `host.Context` describes the full CLI provider with all four path methods. [Provider types](../crates/fino/stdlib/path-types.luau) · [CLI and embedding tests](../crates/fino/tests/path_operations.rs)

## Directory creation

<!-- sample: wrap=ctx files="reports/" -->

```luau
local fs = require("@fino/fs")

fs.mkdir(ctx, "reports/archive", {parents = true})
```

`fs.mkdir(ctx, path, options?)` creates a directory. By default, it requires an existing parent and raises if the destination already exists. Set `parents = true` to create missing parents and accept an existing directory. Both modes raise on a file at the destination and require a non-empty UTF-8 path. The disk provider uses the host OS's directory and symlink resolution rules.

The CLI provides `ctx.fs.mkdir` on its disk-backed context. Embedded callers can use `fino::disk_filesystem(&lua)` or supply `mkdir(path, options?)` on their own `ctx.fs` table. The Luau wrapper accepts the narrow `MkdirContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_mkdir.rs)

## Directory removal

<!-- sample: wrap=ctx files="scratch/empty/,scratch/reports/" -->

```luau
local fs = require("@fino/fs")

fs.rmdir(ctx, "scratch/empty")
fs.rmdir(ctx, "scratch/reports", {recursive = true})
```

`fs.rmdir(ctx, path, options?)` removes an empty directory by default. Set `recursive = true` to remove a directory and its contents. A missing directory or a regular file raises in either mode. The path must name a directory and may have trailing separators. The disk provider rejects roots, a final `.` or `..`, and symlinks at the destination, including ones with trailing separators. Recursive removal unlinks symlinks inside the tree and preserves their targets. The OS resolves the path leading up to the destination. A recursive removal that encounters a filesystem error may already have removed some entries.

The disk provider checks for an interruption before it starts and performs the removal synchronously, without stopping part way. A Ctrl-C that the script already caught does not stop the call: see [clean-up](reference/task.md). Embedded callers can use the disk provider or supply `rmdir(path, options?)` on their own `ctx.fs` table. The wrapper accepts the narrow `RmdirContext`. [Provider types](../crates/fino/stdlib/fs-types.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_rmdir.rs)

## Directory walking

`fs.walk(ctx, directory, maxDepth?)` returns a lazy iterator of entries with `path`, `name`, `kind`, and `depth`. It starts with the root's children at depth one and yields directories before their descendants, with siblings in name order. Omit the limit to walk the entire tree or pass a non-negative integer. Zero yields no entries. The iterator treats provider-reported symlinks as leaves.

<!-- before
local fs = require("@fino/fs")
-->
<!-- sample: wrap=ctx files="src/,src/main.luau" -->

```luau
for entry in fs.walk(ctx, "src", 2) do
    print(entry.depth, entry.kind, entry.path)
end
```

Each directory is listed as traversal reaches it. A missing root fails on the first iteration, and another call to the iterator retries a failed listing. The walker retains entries from the active branch's directory lists. Embedded callers can supply their own `ctx.fs.list` and `ctx.path.join` providers. The listing provider supplies single child names relative to the directory it was given. [Runnable script](../crates/fino/examples/fs-walk.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_walk.rs)

## Scoped temporary paths

`fs.temp_dir(ctx, scope, parent?)` creates an empty directory and `fs.temp_file(ctx, scope, parent?)` creates an empty file. Each returns an absolute path under the resolved parent. Supply an existing parent directory or omit it to use the system temporary directory. The disk provider resolves symlinks in that parent before allocating a path.

<!-- sample: wrap=ctx -->

```luau
local fs = require("@fino/fs")
local task = require("@fino/task")

task.scope(ctx, function(scope)
    local scratch = fs.temp_dir(ctx, scope)
    local report = fs.temp_file(ctx, scope, scratch)
    fs.write(ctx, report, "temporary report")
end)
```

The host removes the file and recursively removes the directory at its original path when the scope completes, fails, or is cancelled. Paths are owned by the scope and can be shared with sibling tasks. Cleanup runs synchronously at scope exit and skips missing paths. Keep resources at their allocated paths for automatic cleanup. Abrupt process termination can leave paths behind. Cleanup errors surface through the scope, and other registered resources still get their cleanup callbacks.

On Unix, the disk provider creates temporary directories with owner-only access and temporary files with owner-only read and write permissions, filtered by the process umask. Embedded callers use `fino::standard_context` for the scope owner and `fino::disk_filesystem` for the paths. [Runnable script](../crates/fino/examples/fs-temporary.luau) · [CLI and embedding tests](../crates/fino/tests/filesystem_temporary.rs)
