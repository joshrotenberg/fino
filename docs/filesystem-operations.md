# Filesystem writes and metadata

The disk-backed `@fino/fs` provider supports whole-file byte writes and metadata from the CLI and a caller-owned Rust VM.

```luau
local fs = require("@fino/fs")

fs.write(ctx, "report.bin", string.char(0, 255, 10))
local info = assert(fs.metadata(ctx, "report.bin"))
assert(info.kind == "file" and info.size == 3)
```

- `fs.write(ctx, path, contents)` creates or replaces a regular file in an existing directory. It rejects read-only destinations, directories, and final symlinks detected at lookup. The disk provider stages the bytes in a sibling `.fino-write-*` file and publishes the complete file by rename. Watchers may see the staging file. The durability of a recent write across a crash follows the host filesystem's buffering and sync policy.
- On Unix, new files use ordinary file permissions filtered by the umask. Replacement installs a new inode and copies the previous file's basic read, write, and execute bits. Existing open handles and hard links keep referring to the old file, where its special mode bits, extended attributes, and ACLs remain. The host filesystem sets the new file's ownership and inherited attributes. On Windows, replacement follows the destination's sharing rules.
- `fs.metadata(ctx, path)` returns `nil` for a missing path and raises for other filesystem errors. The result has `kind` and `readonly`, `size` in bytes for a regular file, and `modified` in seconds since the Unix epoch when the filesystem supplies a modification time. Metadata describes a final symlink itself, including a dangling link. On Unix, `readonly` means every file write bit is clear.

Use `fino::disk_filesystem(&lua)` for the disk provider. An embedding host can supply the same `write(path, contents)` and `metadata(path)` functions on its own `ctx.fs` table. The read-only provider callback and Lune filesystem compatibility API keep their existing contracts. [Provider types](../crates/fino/stdlib/fs-types.luau) · [Rust and CLI tests](../crates/fino/tests/filesystem_write.rs)

```sh
demo=$(mktemp -d)
cargo run --locked -p fino -- crates/fino/examples/fs-write.luau "$demo/report.bin"
```

The script expects a new path. It replaces its initial file with a three-byte binary payload and prints `file 3 bytes`. The integration test runs the same script from the CLI and from Rust with disk and virtual providers. [Runnable script](../crates/fino/examples/fs-write.luau)
