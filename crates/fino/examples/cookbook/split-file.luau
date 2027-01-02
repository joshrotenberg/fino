--!strict
-- fino: script
-- Split a file into numbered parts of at most LINES lines: big.csv.001, big.csv.002 and so on.
-- `cat big.csv.[0-9]*` gives the file back. The whole file is read into memory.
-- Exits with 1 when FILE cannot be read or old parts are there, and 2 for wrong usage.
-- Usage: fino split-file.luau FILE LINES
-- Replaces: `split -l 1000 big.csv big.csv.` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: split-file.luau FILE LINES")
end
local file = argv[1]
local size = tonumber(argv[2]) or 0
if size < 1 or size % 1 ~= 0 then
    process.exit(ctx, 2, `LINES must be a whole number from 1, not "{argv[2]}"`)
end

-- Cut the text instead of joining lines, so that every byte and line ending stays the same.
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parts: {string} = {}
local first, position, lines = 1, 1, 0
while position <= #text do
    position = (string.find(text, "\n", position, true) or #text) + 1
    lines += 1
    if lines == size or position > #text then
        table.insert(parts, string.sub(text, first, position - 1))
        first, lines = position, 0
    end
end

-- Parts left from an earlier run would end up in the joined file.
local prefix = (path.basename(ctx, file) or file) .. "."
for _, entry in fs.list(ctx, path.dirname(ctx, file)) do
    local number = string.sub(entry.name, #prefix + 1)
    if string.sub(entry.name, 1, #prefix) == prefix and string.match(number, "^%d%d%d+$") then
        process.exit(ctx, 1, `{entry.name} exists: remove the old parts first`)
    end
end

-- Equal widths keep the parts in order for the shell.
local width = math.max(3, #tostring(#parts))
for index, part in parts do
    local name = file .. "." .. string.format(`%0{width}d`, index)
    fs.write(ctx, name, part)
    io.write_line(ctx, name)
end
