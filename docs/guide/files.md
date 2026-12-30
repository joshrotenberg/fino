# Files and directories

`@fino/fs` reads, writes, lists and changes files. `@fino/path` joins and splits paths. Paths are text, and a relative path starts at the current working directory. When an operation fails, the function raises an error that names the path and the reason.

## Read and write a file

`fs.read` returns the whole file as a string. `fs.write` creates the file or replaces everything in it. The directory must exist.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.write(ctx, "todo.txt", "buy tea\ncall Ada\n")

local text = fs.read(ctx, "todo.txt")
print(#text .. " bytes")

for number, line in fs.read_lines(ctx, "todo.txt") do
    print(number, line)
end

-- There is no append mode: read, add and write back.
fs.write(ctx, "todo.txt", text .. "write the report\n")
print(#fs.read_lines(ctx, "todo.txt"))
```

<!-- sample: output -->

```text
17 bytes
1	buy tea
2	call Ada
3
```

## Test whether a path exists

`fs.metadata` returns `nil` when nothing exists at the path.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local info = fs.metadata(ctx, "todo.txt")
if info ~= nil then
    print(info.kind, info.size)
end
print(fs.metadata(ctx, "missing.txt") == nil)
```

<!-- sample: output -->

```text
file	34
true
```

`info.kind` is `"file"`, `"directory"`, `"symlink"` or another kind. `info.modified` is the time of the last change in seconds, which `os.date` can format.

## Create, copy, move and delete

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "backup/2026", {parents = true})
fs.copy_file(ctx, "todo.txt", "backup/2026/todo.txt", {overwrite = true})
fs.move_file(ctx, "todo.txt", "done.txt")
fs.remove_file(ctx, "done.txt")
fs.copy_dir(ctx, "backup", "archive")
fs.rmdir(ctx, "backup", {recursive = true})
print(#fs.read_lines(ctx, "archive/2026/todo.txt"))
```

<!-- sample: output -->

```text
3
```

The destination of a copy or move is the full new path, not a directory to put the file in. Without `overwrite = true`, an existing destination raises an error. [Every operation and option](../filesystem-operations.md)

## List and search a directory

`fs.list` returns the entries directly inside a directory. `fs.walk` visits everything below it. `fs.glob` returns the files that match a pattern, where `**` stands for any number of directories.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

fs.mkdir(ctx, "site/images", {parents = true})
fs.write(ctx, "site/index.html", "<h1>hello</h1>")
fs.write(ctx, "site/images/logo.svg", "<svg/>")

for _, entry in fs.list(ctx, "site") do
    print(entry.kind, entry.name)
end
for entry in fs.walk(ctx, "site") do
    print(string.rep("  ", entry.depth) .. entry.name)
end

local bytes = 0
for _, file in fs.glob(ctx, "site", "**/*") do
    bytes += #fs.read(ctx, file)
end
print(bytes)

local logo = path.join(ctx, "site", "images/logo.svg")
print(path.basename(ctx, logo), path.dirname(ctx, logo))
```

<!-- sample: output -->

```text
directory	images
file	index.html
  images
    logo.svg
  index.html
20
logo.svg	site/images
```

## Use a temporary directory

A temporary directory belongs to a task scope and is deleted when the scope ends, also after an error.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local kept = ""
task.scope(ctx, function(scope)
    local scratch = fs.temp_dir(ctx, scope)
    fs.write(ctx, scratch .. "/draft.txt", "draft")
    kept = scratch
end)
print(fs.metadata(ctx, kept) == nil)
```

<!-- sample: output -->

```text
true
```

## Lines in detail

Import `@fino/fs` and call `fs.read(ctx, path)` for the whole file as one byte string, or `fs.read_lines(ctx, path)` for its lines. `read_lines` returns a dense Luau array of strings. It preserves blank lines and file bytes, treats LF and CRLF as line endings, and returns an empty array for an empty file. It reads the whole file through `ctx.fs.read`. The CLI supplies a disk provider. An embedder can construct a provider with `fino::filesystem` or supply its own table with the same shape. The `@fino/fs-types` import provides the Luau types used to check this contract. Both import names are reserved for Fino's shipped modules. [Fino implementation](../../crates/fino/stdlib/fs.luau) · [Luau types](../../crates/fino/stdlib/fs-types.luau) · [Rust example](../../crates/fino/examples/embed_read_lines.rs)

<!-- sample: checkout -->

```sh
script=crates/fino/examples/read-lines/main.luau
notes=$(mktemp)
printf 'alpha\r\n\nbeta\n' > "$notes"
fino check "$script"
fino "$script" "$notes"
cargo run --locked --example embed_read_lines
```

<!-- sample: output -->

```text
alpha||beta
alpha||beta
```

The two lines come from the CLI and from Rust. The Rust example serves the bytes from memory. The checker follows the imports and checks the call without reading the input file. The provider accepts UTF-8 paths and reports read failures with the path.

Build a standalone executable with `fino build "$script" -o read-lines` or add `--bytecode`. The runner ships the standard-library sources and includes the example's imported modules in either bundle format. The relocated executable needs the input file at runtime. Start it with `-i "$notes"` and use `:source module.read_lines` to see the shipped Luau definition.

## Example: summarize a directory

The file-summary task imports `@fino/fs` to list entries and `@fino/path` to join a directory with each filename. It reports bytes, LF-delimited lines, and ASCII-whitespace-separated words. Directory mode takes one directory and summarizes its immediate regular files in filename order. It skips entries listed as subdirectories or symlinks. It opens the selected paths after listing them. For explicit files in argument order, use the named `report` task. [Luau script](../../crates/fino/examples/file-summary/main.luau)

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/file-summary/main.luau
fino check "$script"
fino "$script" "$data"
cargo run --quiet --locked --example embed_file_summary -- "$data"
fino task "$script" report "$data/notes.txt"
```

<!-- sample: output -->

```text
...
TOTAL: 13 bytes, 2 lines, 3 words
...
TOTAL: 13 bytes, 2 lines, 3 words
...
```

Both directory runs print the same rows and the same total. The Rust host supplies `ctx.fs`, `ctx.path`, and a checked `ctx.io.write_line` callback. `fs.list` returns a sorted array of tables with `name` and `kind` fields. `path.join` follows the host OS's path rules, including replacing the base when the second path is absolute. Paths and directory entry names must be UTF-8. [Rust host](../../crates/fino/examples/embed_file_summary.rs)

Start with `-i` to inspect the returned report. After editing a row, call `workspace.refresh()` to recompute totals from the same in-memory rows. `workspace.format()` returns the current text report.

## Example: summarize files recursively

`fs.glob(ctx, directory, pattern)` returns matching regular file paths in lexical order. Match against paths relative to `directory` using `/` between components. `*`, `?`, and character classes match within a component. A whole `**` component spans any number of directories. Matching is case-sensitive and includes dotfiles. The disk provider skips non-UTF-8 names and entries reported as symlinks below the starting directory. It returns paths joined to the supplied directory in the host OS's format. An unmatched pattern produces an empty array. [Filesystem types](../../crates/fino/stdlib/fs-types.luau)

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
mkdir -p "$data/notes/drafts"
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/notes/drafts/more.txt"
printf 'ignored' > "$data/notes/drafts/skip.csv"
fino task crates/fino/examples/file-summary/main.luau glob "$data" '**/*.txt'
fino crates/fino/examples/file-summary/report.luau "$data" '**/*.txt'
```

<!-- sample: output -->

```text
...
TOTAL: 13 bytes, 2 lines, 3 words
...
TOTAL: 13 bytes, 2 lines, 3 words
```

Both entries use the same report code and print the same two file rows and the same total. A Rust host can run either entry with `fino::disk_filesystem` or supply a `ctx.fs.glob` provider that returns file paths. [Named task](../../crates/fino/examples/file-summary/main.luau) · [Luau script](../../crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](../../crates/fino/tests/file_summary.rs)

## Limits

The strict checker can accept unknown keys in inline filesystem option tables. The disk provider rejects them at runtime before changing any files or directories. [Filesystem options](../filesystem-operations.md#option-tables)
