--!strict
-- fino: script
-- Write a SHA256SUMS file for a directory, or verify the files against it.
-- Files can have up to 16 MiB. Symlinks are not listed.
-- Exits with 1 when a file does not match, and 2 for wrong usage, a DIRECTORY that
-- is missing or is a file, a file in it that cannot be read or a list that cannot be read, is empty or is damaged.
-- Usage: fino checksums.luau [--check] DIRECTORY
-- Replaces: `sha256sum * > SHA256SUMS` and `sha256sum -c SHA256SUMS` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "checksums",
    arguments = {directory = cli.string({help = "The files to list"})},
    options = {check = cli.flag({help = "Compare the files with the list"})},
})
local check = args.check
-- An empty name adds the separator, so the prefix can be cut from every path below.
local root = path.join(ctx, path.normalize(ctx, args.directory), "")
local list = path.join(ctx, root, "SHA256SUMS")

local LIMIT = 16 * 1024 * 1024 -- of hash.sha256. Reading with it gives an error that names the file.
local function digest(file: string): string
    return hash.sha256(fs.read_bounded(ctx, file, LIMIT))
end

local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {root}`) end
if not check then
    local lines: {string} = {}
    for entry in fs.walk(ctx, root) do
        if entry.kind == "file" and entry.path ~= list then
            -- The last character of the root is the separator, which is a backslash only on Windows.
            local name = string.gsub(string.sub(entry.path, #root + 1), string.sub(root, -1), "/")
            assert(string.find(name, "\n") == nil, `the list cannot hold a name with a line break: {name}`)
            local readable, sum = pcall(digest, entry.path)
            if not readable then process.exit(ctx, 2, `{entry.path} cannot be read or is over 16 MiB`) end
            table.insert(lines, `{sum}  {name}\n`)
        end
    end
    fs.write(ctx, list, table.concat(lines))
    io.write_line(ctx, `{#lines} files in {list}`)
    return
end

local read, lines = pcall(fs.read_lines, ctx, list)
if not read then
    process.exit(ctx, 2, `cannot read {list}`)
end
local total, bad = 0, 0
for number, line in lines do
    -- An asterisk before the name marks a file that sha256sum read in binary mode.
    local expected, name = string.match(line, "^(%x+) [ *](.+)$")
    if expected == nil or name == nil or #expected ~= 64 then
        process.exit(ctx, 2, `{list}:{number}: expected a SHA-256 digest and a file name`)
        return -- so that the checker knows that the values below are not nil
    end
    local file = path.join(ctx, root, name)
    local result, found = "OK", fs.metadata(ctx, file)
    if found == nil then
        result = "MISSING"
    elseif (found.size or 0) > LIMIT then
        result = "TOO LARGE (over 16 MiB)"
    else
        -- A link to nothing or to a directory is found, and cannot be read.
        local readable, actual = pcall(digest, file)
        result = if not readable then "UNREADABLE" elseif actual == string.lower(expected) then "OK" else "FAILED"
    end
    total += 1
    bad += if result == "OK" then 0 else 1
    io.write_line(ctx, `{name}: {result}`)
end
if total == 0 then
    process.exit(ctx, 2, `{list} is empty`)
elseif bad > 0 then
    process.exit(ctx, 1, `{bad} of {total} files do not match {list}`)
end
