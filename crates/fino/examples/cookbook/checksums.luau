--!strict
-- fino: script
-- Write a SHA256SUMS file for a directory, or verify the files against it.
-- Usage: fino checksums.luau [--check] DIRECTORY
-- Replaces: `sha256sum * > SHA256SUMS` and `sha256sum -c SHA256SUMS` (shell)
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local check = argv[1] == "--check"
local directory = argv[if check then 2 else 1] or error("usage: checksums.luau [--check] DIRECTORY")
-- An empty name adds the separator, so the prefix can be cut from every path below.
local root = path.join(ctx, path.normalize(ctx, directory), "")
local list = path.join(ctx, root, "SHA256SUMS")

local function digest(file: string): string
    -- The limit of hash.sha256. Reading with it gives an error that names the file.
    return hash.sha256(fs.read_bounded(ctx, file, 16 * 1024 * 1024))
end

if not check then
    local lines: {string} = {}
    for entry in fs.walk(ctx, root) do
        if entry.kind == "file" and entry.path ~= list then
            local name = string.gsub(string.sub(entry.path, #root + 1), "\\", "/")
            table.insert(lines, `{digest(entry.path)}  {name}\n`)
        end
    end
    fs.write(ctx, list, table.concat(lines))
    io.write_line(ctx, `{#lines} files in {list}`)
    return
end

local total, bad = 0, 0
for number, line in fs.read_lines(ctx, list) do
    -- An asterisk before the name marks a file that sha256sum read in binary mode.
    local expected, name = string.match(line, "^(%x+) [ *](.+)$")
    if expected == nil or name == nil or #expected ~= 64 then
        error(`{list}:{number}: expected a SHA-256 digest and a file name`)
    end
    local file = path.join(ctx, root, name)
    local result = "OK"
    if fs.metadata(ctx, file) == nil then
        result = "MISSING"
    elseif digest(file) ~= string.lower(expected) then
        result = "FAILED"
    end
    total += 1
    bad += if result == "OK" then 0 else 1
    io.write_line(ctx, `{name}: {result}`)
end
if bad > 0 then
    error(`{bad} of {total} files do not match {list}`)
end
