<!-- Generated from crates/fino/reference/lune-fs.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# @lune/fs

Read files and list directories with the function names that the Lune runtime uses, for scripts written for Lune.

```luau
local fs = require("@lune/fs")
```

Only two functions of Lune's `@lune/fs` exist here: `readFile` and `readDir`. The other nine are missing. `fino check` reports a use of them in a strict script, and at run time they are `nil`. Lune is compared at version 0.11.2.

In new code, and in place of the missing functions, use `@fino/fs`. Its functions take `ctx` first:

- `writeFile`: `fs.write`. It replaces the file by a rename and refuses a symbolic link as the target.
- `writeDir`: `fs.mkdir` with `{parents = true}`.
- `removeFile`: `fs.remove_file`.
- `removeDir`: `fs.rmdir` with `{recursive = true}`.
- `metadata`, `isFile` and `isDir`: `fs.metadata`. It returns `nil` for a missing path, where Lune returns a table with `exists = false`.
- `move`: `fs.move_file`, for files and symbolic links only.
- `copy`: `fs.copy_file` or `fs.copy_dir`.

The functions take no `ctx`. A relative path starts at the current working directory. While one of them works, other tasks in the script wait. In Lune, other threads continue.

- [`fs.readFile`](#fsreadfile): Returns the whole contents of a file as a string.
- [`fs.readDir`](#fsreaddir): Returns the names of the entries directly inside a directory, as Lune does: files, directories and hidden entries, without the path in front.

## fs.readFile

```luau
fs.readFile(path: string): string
```

Returns the whole contents of a file as a string. The string can hold any bytes, as in Lune. Raises when the file is missing, is a directory or cannot be read. The error text differs from Lune's and starts with `fs.read` and the path.

File `config.txt`:

```text
debug=true
```

Example:

```luau
--!strict
local fs = require("@lune/fs")

local function main()
    print(#fs.readFile("config.txt"))

    local ok, message = pcall(fs.readFile, "missing.txt")
    print(ok, string.find(tostring(message), 'fs.read "missing.txt"', 1, true) ~= nil)
end

return {main = main}
```

Output:

```text
11
false	true
```

## fs.readDir

```luau
fs.readDir(path: string): {string}
```

Returns the names of the entries directly inside a directory, as Lune does: files, directories and hidden entries, without the path in front. The order is not specified, so sort the names when it matters. An empty directory gives an empty array.

Raises when the path is missing or is not a directory, or when a name is not UTF-8. The error text starts with `fs.list` and the path.

File `notes/b.txt`:

```text
b
```

File `notes/a.txt`:

```text
a
```

Example:

```luau
--!strict
-- fino: script
local fs = require("@lune/fs")

local names = fs.readDir("notes")
table.sort(names)
for _, name in names do
    print(name, #fs.readFile("notes/" .. name))
end
```

Output:

```text
a.txt	2
b.txt	2
```
