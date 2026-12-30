--!strict
-- fino: script
-- Rotate a log: FILE becomes FILE.1, FILE.1 becomes FILE.2, and only KEEP old logs stay.
-- Nothing changes without --write. A program that has the log open goes on writing to FILE.1.
-- Usage: fino log-rotate.luau [--write] FILE KEEP
-- Replaces: `rm -f app.log.3; mv app.log.2 app.log.3; mv app.log.1 app.log.2; mv app.log app.log.1` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if write then
    table.remove(argv, 1)
end
if #argv ~= 2 then
    error("usage: log-rotate.luau [--write] FILE KEEP", 0)
end
local file = argv[1]
local keep = tonumber(argv[2])
if keep == nil or keep < 1 or keep > 99 or keep % 1 ~= 0 then
    error(`KEEP must be a whole number from 1 to 99, not "{argv[2]}"`, 0)
end

local log = fs.metadata(ctx, file)
if log == nil or log.kind ~= "file" then
    error(`{file} is not a file`, 0)
elseif log.size == 0 then
    -- Rotating an empty log would push out an old one for nothing.
    io.write_line(ctx, `{file} is empty, nothing to do`)
    return
end

-- At most two digits, so that a dated log such as app.log.20260102 is not taken for an old one.
local numbers: {number} = {0}
local prefix = (path.basename(ctx, file) or file) .. "."
for _, entry in fs.list(ctx, path.dirname(ctx, file)) do
    local digits = string.match(string.sub(entry.name, #prefix + 1), "^[1-9]%d?$")
    if digits ~= nil and string.sub(entry.name, 1, #prefix) == prefix then
        table.insert(numbers, assert(tonumber(digits)))
    end
end

-- The highest number goes first, so each name is free when the next log needs it.
table.sort(numbers, function(a: number, b: number) return a > b end)
for _, number in numbers do
    local from = if number == 0 then file else `{file}.{number}`
    local to = `{file}.{number + 1}`
    if write and number >= keep then
        fs.remove_file(ctx, from)
    elseif write then
        fs.move_file(ctx, from, to)
    end
    io.write_line(ctx, if number >= keep then `delete {from}` else `{from} -> {to}`)
end
if not write then
    io.write_line(ctx, "nothing changed (add --write)")
end
