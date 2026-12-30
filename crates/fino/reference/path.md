Join, normalize and split file paths as text, without touching the disk.

Every function takes the script's `ctx` first. The path does not have to exist, and symbolic links are not followed. Each function raises when a path is not a string or is not UTF-8 text.

The rules are those of the operating system that runs the script:

- On Unix, which includes macOS and Linux, `/` is the only separator. A backslash is an ordinary character in a name, so `C:\x` is one name. There are no drives.
- On Windows, both `\` and `/` separate names, and Fino writes `\`. A path can start with a drive such as `C:` or a network share such as `\\server\share`.

There is no function to get the file extension, to test for an absolute path or to make a path absolute.

## join

Returns `base` and `child` with one separator between them. It adds no separator when `base` already ends in one. It joins two paths, so nest the calls for more.

An absolute `child` replaces `base`: joining `/srv/data` and `/etc/passwd` gives `/etc/passwd`. A `..` in `child` is kept. So `path.join` does not keep the result inside `base`. Check a name that you do not trust before you join it.

An empty `base` gives `child`. An empty `child` gives `base` with a separator at the end. Call `path.normalize` on the result to remove `.`, `..` and repeated separators.

On Windows, a `child` that starts with a drive or a share also replaces `base`. A `child` that starts with a separator but has no drive keeps the drive of `base`, so `C:\a` and `\b` give `C:\b`. Separators inside `base` and `child` stay as they are.

```text file=config/app.txt
port=8080
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

local file = path.join(ctx, "config", "app.txt")
print(fs.read_lines(ctx, file)[1])
```

```text
port=8080
```

```luau platforms=unix reason="Windows prints `\` in these paths"
--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

print(path.join(ctx, path.join(ctx, "srv", "data"), "june.csv"))
print(path.join(ctx, "srv/", "data"))
print(path.join(ctx, "/srv/data", "/etc/passwd"))
print(path.join(ctx, "/srv/data", "../logs"))
```

```text
srv/data/june.csv
srv/data
/etc/passwd
/srv/data/../logs
```

## normalize

Returns the shortest form of a path by its text alone. It removes `.`, repeated separators and a separator at the end, and it removes each `..` together with the name before it. A relative path stays relative. It keeps a `..` at the start of a relative path and drops one directly after the root. An empty path, or one that cancels out, gives `.`.

Because it does not look at the disk, the result can name a different file when a directory before `..` is a symbolic link.

On Windows it also changes each `/` to `\`. It keeps the drive or share, and `C:a\..` gives `C:`. A path that starts with `\\?\` or `\\.\` is returned unchanged.

```luau platforms=unix reason="Windows prints `\` in these paths"
--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

print(path.normalize(ctx, "./src//lib/../main.luau"))
print(path.normalize(ctx, "build/"))
print(path.normalize(ctx, "../../shared"), path.normalize(ctx, "/../etc"))
print(path.normalize(ctx, "src/.."), path.normalize(ctx, ""))
```

```text
src/main.luau
build
../../shared	/etc
.	.
```

## basename

Returns the last name in a path, with its extension. A separator or `/.` at the end is ignored. Returns `nil` when the path has no last name: an empty path, a root, `.`, or a path that ends in `..`.

On Windows, a drive or a share alone also gives `nil`, and `C:notes.txt` gives `notes.txt`.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

print(path.basename(ctx, "reports/2026/june.csv"))
print(path.basename(ctx, "reports/2026/"))
print(path.basename(ctx, "/"), path.basename(ctx, "reports/.."))
```

```text
june.csv
2026
nil	nil
```

## dirname

Returns the path without its last name. A path with one name gives `.`, and so does an empty path. A root gives itself, so a loop that climbs with `path.dirname` must stop when the result no longer changes.

The rest of the text is not normalized. A `..` at the end counts as a name here, so `a/..` gives `a`. Call `path.normalize` first when the path can contain `..`.

On Windows, `C:\` and `\\server\share\` are roots, and `C:notes.txt` gives `C:`.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

print(path.dirname(ctx, "reports/june.csv"))
print(path.dirname(ctx, "reports/"), path.dirname(ctx, "june.csv"))
```

```text
reports
.	.
```
