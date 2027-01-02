--!strict
-- fino: script
-- Rotate a log: FILE becomes FILE.1, FILE.1 becomes FILE.2, and only KEEP old logs stay.
-- Nothing changes without --write. A program that has the log open goes on writing to FILE.1.
-- A log over KEEP is deleted also when a lower number is free.
-- Exits with 1 when something else is in the place of an old log, and 2 for wrong usage or a FILE
-- that is not a file.
-- Usage: fino log-rotate.luau [--write] FILE KEEP
-- Replaces: `for n in 2 1; do [ -e app.log.$n ] && mv -f app.log.$n app.log.$((n + 1)); done; mv app.log app.log.1` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "log-rotate",
    arguments = {
        file = cli.string({help = "The log"}),
        keep = cli.integer({help = "How many old logs to keep, from 1 to 99"}),
    },
    options = {write = cli.flag({help = "Rotate the log, not only show the plan"})},
})
local write, file, keep = args.write, args.file, args.keep
if keep < 1 or keep > 99 then
    process.exit(ctx, 2, `KEEP must be a whole number from 1 to 99, not {keep}`)
end

local log = fs.metadata(ctx, file)
if log == nil or log.kind ~= "file" then
    process.exit(ctx, 2, `{file} is not a file`)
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
        -- Checked before the first change, because a rotation that stops half way loses a log.
        if entry.kind ~= "file" then
            process.exit(ctx, 1, `{entry.name} is a {entry.kind}, not an old log, so nothing was changed`)
        end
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
