# Files and directories

`@fino/fs` reads, writes, lists and changes files. `@fino/path` joins and splits paths. Paths are text, and a relative path starts at the current working directory. When an operation fails, the function raises an error that names the path and the reason.

Every function, option and limit: [`fs`](../reference/fs.md) and [`path`](../reference/path.md) in the module reference.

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

-- There is no append mode. For a file that only this script changes, read, add and write back.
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

`fs.read_lines` removes LF and CRLF line endings and keeps blank lines.

On macOS and Linux, `fs.write_new` creates a file only if nothing has that name, and sets who may read it. `0x180` is mode 600: only you can read and write the file.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.write_new(ctx, "token.txt", "secret\n", 0x180)
print(string.format("%o", assert(assert(fs.metadata(ctx, "token.txt")).mode)))
print((pcall(fs.write_new, ctx, "token.txt", "other\n", 0x180)))
```

<!-- sample: output -->

```text
600
false
```

[Creating a file with a mode](../filesystem-operations.md#creating-a-file-with-a-mode)

## Add to a file from several runs

Reading, adding and writing back loses lines when two runs overlap, for example in a log that a scheduled job writes. Both read the same old text, and the last one to write wins. No error is raised. Let the shell append instead. It adds the line at the end without reading the file.

<!-- sample: file=log.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function append_line(file: string, line: string)
    local result = process.shell(ctx, [[printf '%s\n' "$1" >> "$2"]], {line, file})
    if not result.success then
        error(`cannot append to {file}: {result.stderr}`, 0)
    end
end

append_line("visits.log", argv[1] or error("usage: fino log.luau LINE", 0))
```

```sh
for name in Ada Grace Lin Mei; do
    fino log.luau "$name" &
done
wait
sort visits.log
```

<!-- sample: output -->

```text
Ada
Grace
Lin
Mei
```

This suits short lines on a local disk, on macOS and Linux. When several runs change the same records, use [SQLite](sqlite.md).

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

`info.kind` is `"file"`, `"directory"`, `"symlink"` or `"other"`. `info.modified` is the time of the last change in seconds, which `os.date` can format.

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

The destination of a copy or move is the full new path, not a directory to put the file in. Without `overwrite = true`, an existing destination raises an error. `fs.move_file` moves files, not directories. To move a directory, run `mv` with [`process.run`](commands.md). `fs.write` refuses a path that is a symbolic link, which many configuration files in a home directory are. Write to the file that the link points to. [Every operation and option](../filesystem-operations.md)

## Change the permissions of a file

`@fino/fs` has no function that changes the permissions of an existing file. Run `chmod` on macOS and Linux. `info.mode` from `fs.metadata` holds the permissions as a number.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local function chmod(mode: string, file: string)
    local result = process.run(ctx, {"chmod", "--", mode, file})
    if not result.success then
        error(`cannot change the permissions of {file}: {result.stderr}`, 0)
    end
end

fs.write(ctx, "hello.sh", "#!/bin/sh\necho hello\n")
chmod("755", "./hello.sh")
print(process.run(ctx, {"./hello.sh"}).stdout)

fs.write(ctx, "hello.sh", "#!/bin/sh\necho hello again\n")
print(string.format("%o", assert(assert(fs.metadata(ctx, "hello.sh")).mode)))
```

<!-- sample: output -->

```text
hello

755
```

The `--` lets the name of the file start with a dash. `fs.write` keeps the permissions of a file that it replaces. For a secret, create the file with [`fs.write_new`](#read-and-write-a-file). With `fs.write` and then `chmod`, others may be able to read the file before the change.

## List and search a directory

`fs.list` returns the entries directly inside a directory. `fs.walk` visits everything below it. `fs.glob` returns the files that match a pattern, where `**` stands for any number of directories. Matching is case-sensitive and includes names that start with a dot.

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

A temporary directory belongs to a task scope and is deleted when the scope ends, also after an error or Ctrl-C. It stays behind when another program ends Fino with a signal such as `SIGTERM`.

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

`fino check` reports a misspelled option such as `{recursiv = true}` when the table is written in the call. The function also raises an error for it when the script runs, before it changes anything. [Find a wrong option](checking.md#find-a-wrong-option)

[Example programs that read and summarize files](repository-examples.md)
