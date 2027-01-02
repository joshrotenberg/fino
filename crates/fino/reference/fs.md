Read, write, copy, move, find and watch files and directories.

Every function takes the script's `ctx` first. Paths are text. A relative path starts at the current working directory. When an operation fails, the function raises an error that names the function, the path and the reason from the operating system. Use `pcall` to handle it. File contents are Luau strings, which can hold any bytes.

After a script caught a Ctrl-C the functions here still work, so it can remove its own files. [Clean-up](task.md) has the one rule they follow, also for deadlines. `watch.next` is the one that can wait.

## read

Returns the whole contents of a file as a string. It has no size limit of its own, so use `fs.read_bounded` for input that you do not trust. Raises when the file is missing or cannot be read.

```text file=greeting.txt
hello
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local text = fs.read(ctx, "greeting.txt")
print(#text, string.upper(text))

local ok, message = pcall(function()
    return fs.read(ctx, "missing.txt")
end)
print(ok, string.find(tostring(message), 'fs.read "missing.txt"', 1, true) ~= nil)
```

```text
6	HELLO

false	true
```

## read_bounded

Returns the whole contents of a file, and raises when the file has more than `maxBytes` bytes. A file of exactly `maxBytes` bytes is accepted. Nothing is returned for a file that is too large. `maxBytes` is a whole number from 0 to 9007199254740991. The largest string that Luau can hold is 1 GiB, which limits the result as well.

```text file=small.txt
12345
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

print(#fs.read_bounded(ctx, "small.txt", 6))

local ok, message = pcall(function()
    return fs.read_bounded(ctx, "small.txt", 5)
end)
print(ok, message)
```

```text
6
false	fs.read_bounded "small.txt": input exceeds 5 bytes
```

## read_lines

Reads a whole file and returns an array of its lines without their line endings. Both `\n` and `\r\n` end a line. Empty lines are kept. A line ending at the end of the file does not add an empty last line, and an empty file gives an empty array.

```text file=names.txt
Ada

Grace
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

for number, line in fs.read_lines(ctx, "names.txt") do
    print(number, line)
end
```

```text
1	Ada
2	
3	Grace
```

## write

Writes `contents` to a file. It creates the file or replaces everything in it. The directory must exist. There is no append mode: read the file, add to the text and write it back.

The new contents appear all at once, because Fino writes a temporary file next to the target and renames it. A reader never sees half of a write. On Unix, a replaced file keeps its permissions. Other hard links to the old file keep the old contents.

Raises when the path is a directory or a symbolic link, or when the existing file is read-only.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.write(ctx, "log.txt", "first\n")
fs.write(ctx, "log.txt", fs.read(ctx, "log.txt") .. "second\n")
print(fs.read(ctx, "log.txt"))
```

```text
first
second

```

## write_new

Creates a file with the given permissions and contents. Use it for a file that others must not read, because `fs.write` cannot set permissions. No function changes the permissions of an existing file. On Linux and macOS, run `chmod` with `process.run`. `fs.write_new` works on Linux and macOS and raises on other systems.

`mode` is a whole number from 0 to 511 with the permission bits of Unix. They are usually written in base 8, which `tonumber` reads: `tonumber("600", 8)` lets only the owner read and write. The process can have a `umask` that removes some of the bits, but the file never gets more than `mode` allows.

The file appears with all its contents at once. Raises when anything exists at the path, a symbolic link included, and when the directory does not exist.

```luau platforms=unix reason="`fs.write_new` raises on Windows"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local private = assert(tonumber("600", 8))
fs.write_new(ctx, "token.txt", "secret", private)

local info = assert(fs.metadata(ctx, "token.txt"))
print(info.mode == private)
print((pcall(fs.write_new, ctx, "token.txt", "other", private)))
```

```text
true
false
```

## remove_file

Deletes one file. For a symbolic link, it deletes the link and leaves the target. Raises when the path is missing, is a directory or ends in a separator. Use `fs.rmdir` for directories.

```text file=old.txt
old
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.remove_file(ctx, "old.txt")
print(fs.metadata(ctx, "old.txt"))
```

```text
nil
```

## copy_file

Copies one regular file. `destination` is the full path of the new file, not a directory to put it in, and its parent directory must exist. Raises when the destination exists, unless `options.overwrite` is `true`. A source that is a symbolic link is followed. On Unix the copy gets the permissions of the source.

```text file=report.txt
total 3
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.copy_file(ctx, "report.txt", "backup.txt")
fs.copy_file(ctx, "report.txt", "backup.txt", {overwrite = true})
print(fs.read(ctx, "backup.txt") == fs.read(ctx, "report.txt"))
```

```text
true
```

## move_file

Moves or renames a file or a symbolic link. `destination` is the full new path, and its parent directory must exist. Raises when the destination exists, unless `options.overwrite` is `true`. It does not move directories.

It also works between two filesystems. There Fino copies the file, puts the copy in place and then deletes the source, so an error at the last step can leave both.

```text file=draft.txt
ready
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "done")
fs.move_file(ctx, "draft.txt", "done/final.txt")
print(fs.metadata(ctx, "draft.txt"), fs.read(ctx, "done/final.txt") == "ready\n")
```

```text
nil	true
```

## symlink

Creates a symbolic link at `link` that points to `target`. The target text is stored as given: a relative target starts at the directory of the link, and the target does not have to exist. Raises when something already exists at `link`.

`targetKind` is `"file"` by default. Only Windows uses it: pass `"directory"` there for a link to a directory. Windows also needs permission to create symbolic links.

```luau platforms=unix reason="Windows needs a permission to create symbolic links"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "release-2")
fs.write(ctx, "release-2/version.txt", "2")
fs.symlink(ctx, "release-2", "current", "directory")
print(fs.read(ctx, "current/version.txt"))
```

```text
2
```

## read_link

Returns the target text of a symbolic link, whether or not the target exists. Raises when the path is missing or is not a symbolic link.

```luau platforms=unix reason="Windows needs a permission to create symbolic links"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.symlink(ctx, "../shared/config.toml", "config.toml")
print(fs.read_link(ctx, "config.toml"))
```

```text
../shared/config.toml
```

## hard_link

Gives an existing file a second name on the same filesystem. Both names refer to the same file, and the file stays until both are deleted. Raises for a directory, when `link` exists, and across filesystems. `fs.write` replaces a file instead of changing it, so after `fs.write` to one name the other name keeps the old contents.

```text file=data.bin
12345
```

```luau platforms=unix reason="Windows reports no link count"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.hard_link(ctx, "data.bin", "same.bin")
local info = assert(fs.metadata(ctx, "data.bin"))
print(info.links, fs.read(ctx, "same.bin") == "12345\n")
```

```text
2	true
```

## mkdir

Creates a directory. Raises when the parent directory is missing or when the path exists. With `options.parents` set to `true`, it creates missing parents and accepts a directory that already exists.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "build/cache", {parents = true})
fs.mkdir(ctx, "build/cache", {parents = true})
print(assert(fs.metadata(ctx, "build/cache")).kind)
```

```text
directory
```

## rmdir

Deletes an empty directory. With `options.recursive` set to `true`, it deletes the directory and everything in it. Symbolic links inside are deleted, not followed. Raises when the path is missing, is a file or is a symbolic link. If a recursive delete fails part of the way, the entries it already deleted are gone.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "old")
fs.write(ctx, "old/a.txt", "a")
fs.rmdir(ctx, "old", {recursive = true})
print(fs.metadata(ctx, "old"))
```

```text
nil
```

## copy_dir

Copies a directory and everything in it. `destination` is the full path of the new directory, and its parent must exist. Raises when the destination exists. With `options.overwrite` set to `true`, the copy replaces the destination as a whole and does not merge with it. The copy appears only when it is complete.

Symbolic links are copied as links with the same target text. Permissions are kept, and copied files get new modification times. The source must be a real directory, and the destination cannot be inside it. It works on macOS, Linux and Android and raises elsewhere.

```luau platforms=linux,macos reason="the function raises an error elsewhere"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "site/css", {parents = true})
fs.write(ctx, "site/css/main.css", "body {}")
fs.copy_dir(ctx, "site", "site-backup")
print(fs.read(ctx, "site-backup/css/main.css"))
```

```text
body {}
```

## metadata

Returns what the filesystem knows about a path, or `nil` when nothing exists there. This makes it the way to test whether a file exists. It describes a symbolic link itself, not its target. Raises for other failures, such as a parent directory that you may not enter.

```text file=notes.txt
12345
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local info = fs.metadata(ctx, "notes.txt")
if info ~= nil then
    print(info.kind, info.size, info.readonly)
end
print(fs.metadata(ctx, "missing.txt") == nil)
```

```text
file	6	false
true
```

## list

Returns the entries directly inside a directory, sorted by name. The sort compares bytes, so capital letters come before small ones. Hidden files are included. Use `fs.walk` to go into subdirectories.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "project")
fs.write(ctx, "project/main.luau", "")
fs.mkdir(ctx, "project/lib")
for _, entry in fs.list(ctx, "project") do
    print(entry.kind, entry.name)
end
```

```text
directory	lib
file	main.luau
```

## walk
<!-- returns: () -> walking.Entry? -->

Returns an iterator over everything inside a directory, for use in a `for` loop. Each directory comes before its contents, and siblings come in name order. The directory itself is not included. Symbolic links are reported and not followed.

`maxDepth` limits how far down it goes: 1 gives only the direct children. Without it, the whole tree is walked. Each directory is read when the loop reaches it, so an error for a missing or unreadable directory comes from the loop. The iterator checks for an interruption when it reads a directory, not for an entry that it has already read. In a script, an interruption is still raised between the steps of the loop.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "src/net", {parents = true})
fs.write(ctx, "src/main.luau", "")
fs.write(ctx, "src/net/http.luau", "")
for entry in fs.walk(ctx, "src") do
    print(entry.depth, entry.kind, entry.name)
end
```

```text
1	file	main.luau
1	directory	net
2	file	http.luau
```

## temp_dir
<!-- returns: string -->

Creates an empty directory and returns its absolute path. When `scope` ends, Fino deletes the directory and everything in it, also when the scope failed or was cancelled. `parent` is an existing directory to create it in. Without it, Fino uses the temporary directory of the system. On Unix only the current user can open the directory.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local path = require("@fino/path")
local task = require("@fino/task")
local ctx = host.arguments(...)

local kept = ""
task.scope(ctx, function(scope)
    kept = fs.temp_dir(ctx, scope)
    fs.write(ctx, path.join(ctx, kept, "part.txt"), "data")
    print(#fs.list(ctx, kept))
end)
print(fs.metadata(ctx, kept) == nil)
```

```text
1
true
```

## temp_file
<!-- returns: string -->

Creates an empty file and returns its absolute path. When `scope` ends, Fino deletes the file, also when the scope failed or was cancelled. `parent` is an existing directory to create it in. Without it, Fino uses the temporary directory of the system. To keep the result, move it away with `fs.move_file` before the scope ends.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local draft = fs.temp_file(ctx, scope, ".")
    fs.write(ctx, draft, "finished")
    fs.move_file(ctx, draft, "report.txt")
end)
print(fs.read(ctx, "report.txt"))
```

```text
finished
```

## glob

Returns the paths of the files under `directory` that match `pattern`, sorted. Each path starts with `directory` as you gave it. Only regular files are returned: directories and symbolic links are left out, and links to directories are not entered.

In a pattern, `*` matches any text within one name, `?` matches one character, `[abc]` matches one of the listed characters, and `**` matches any number of directories. Always separate names with `/`. Names that start with a dot match like any other name. Raises for a malformed pattern and for a pattern that is absolute or contains `.` or `..` as a name.

```luau platforms=unix reason="Windows prints `\` in some of these paths"
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

fs.mkdir(ctx, "src/net", {parents = true})
fs.write(ctx, "src/main.luau", "")
fs.write(ctx, "src/net/http.luau", "")
fs.write(ctx, "src/net/notes.md", "")
print(table.concat(fs.glob(ctx, "src", "*.luau"), " "))
print(table.concat(fs.glob(ctx, "src", "**/*.luau"), " "))
```

```text
src/main.luau
src/main.luau src/net/http.luau
```

## watch

Watches a directory for files that are created, changed, renamed or deleted, until `scope` ends. Set `recursive` to `true` to include subdirectories. By default only the direct children count. Raises when the path is not a directory.

The watch says that something changed and not what. Several changes can arrive as one, so read the directory again after each signal. A change that this script makes counts too.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

fs.mkdir(ctx, "inbox")
task.with_timeout(ctx, 30, function()
    task.scope(ctx, function(scope)
        local watch = fs.watch(ctx, scope, "inbox")
        scope.delay(0.1, function()
            fs.write(ctx, "inbox/order.txt", "1")
        end)
        watch.next()
        print("something changed in inbox")
    end)
end)
```

```text
something changed in inbox
```

## type CopyFileOptions

Options for `fs.copy_file`. Any other key raises an error.

- `overwrite`: replace an existing regular file. Default `false`.

## type MoveFileOptions

Options for `fs.move_file`. Any other key raises an error.

- `overwrite`: replace an existing file or symbolic link. Default `false`.

## type MkdirOptions

Options for `fs.mkdir`. Any other key raises an error.

- `parents`: create missing parent directories and accept a directory that already exists. Default `false`.

## type RmdirOptions

Options for `fs.rmdir`. Any other key raises an error.

- `recursive`: delete the contents of the directory too. Default `false`.

## type CopyDirOptions

Options for `fs.copy_dir`. Any other key raises an error.

- `overwrite`: replace whatever is at the destination. Default `false`.

## type Metadata

What `fs.metadata` returns. It has only the members below. The owner, the group, the creation time and the target of a link are not reported. `fs.read_link` gives the target of a link.

- `kind`: what the path is: `"file"`, `"directory"`, `"symlink"` or `"other"`.
- `size`: the size in bytes of a regular file, and `nil` for anything else.
- `readonly`: `true` when the file is marked read-only. On Unix this means that nobody has write permission. A `false` value does not promise that you may write.
- `mode`: the permission bits on Unix as a number from 0 to 511, and `nil` on Windows. `string.format("%o", mode)` shows them in the usual form, such as `644`.
- `links`: the number of hard links on Unix, and `nil` on Windows.
- `modified`: the last modification time in seconds since 1970-01-01 UTC, with a fraction, or `nil` when the filesystem does not record it. `os.date` formats it.

## type Kind

What an entry is. These four values are the only ones. `"other"` covers sockets, pipes and devices.

## type Entry

One item from `fs.list`.

- `name`: the name without its directory.
- `kind`: `"file"`, `"directory"`, `"symlink"` or `"other"`. A symbolic link is `"symlink"`, whatever it points to.

## type fs-walk.Entry

One item from `fs.walk`.

- `path`: the path of the entry, starting with the directory you passed to `fs.walk`. Pass it to other `fs` functions.
- `name`: the last part of the path.
- `kind`: `"file"`, `"directory"`, `"symlink"` or `"other"`. A symbolic link is `"symlink"`, whatever it points to.
- `depth`: 1 for direct children, 2 for their children and so on.

## type Watch

A directory watch from `fs.watch`. It works until its scope ends.

- `poll`: returns `true` when something changed since the last call to `poll` or `next`, without waiting.
- `next`: returns at once for a change that it has not returned yet, and otherwise waits for one. After a caught Ctrl-C that wait raises. Other tasks in the scope keep running. It has no time limit of its own, so put `task.with_timeout` around the scope to add one.
