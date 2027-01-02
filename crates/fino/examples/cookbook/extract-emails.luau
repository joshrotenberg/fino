--!strict
-- fino: script
-- Print the unique e-mail addresses in a text file, sorted and in lower case.
-- Exits with 1 when FILE cannot be read or searched, and 2 for wrong usage.
-- Usage: fino extract-emails.luau FILE
-- Replaces: `grep -oE '[[:alnum:]._%+-]+@[[:alnum:]-]+(\.[[:alnum:]-]+)+' notes.txt | tr A-Z a-z | sort -u` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local regex = require("@fino/regex")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: extract-emails.luau FILE") end
local file = argv[1]
-- Good enough to find addresses in text. It does not cover every address that RFC 5322 allows.
local ADDRESS = [[[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+]]

local seen: {[string]: boolean} = {}
local addresses: {string} = {}
local read, lines = pcall(fs.read_lines, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
for number, line in lines do
    if utf8.len(line) == nil then
        process.exit(ctx, 1, `{file}:{number}: the text is not UTF-8`)
    end
    -- regex.find_all takes at most 1 MiB, so cut the line into the runs of characters that an
    -- address can have. Only a run with an @ is worth a search.
    for run in string.gmatch(line, "[%w._%%+@-]+") do
        if not string.find(run, "@", 1, true) then
            continue
        elseif #run > 2 ^ 20 then
            process.exit(ctx, 1, `{file}:{number}: {#run} characters without a space are too long to search`)
        end
        for _, match in regex.find_all(ADDRESS, run) do
            local address = string.lower(match.text)
            if not seen[address] then
                seen[address] = true
                table.insert(addresses, address)
            end
        end
    end
end
table.sort(addresses)
for _, address in addresses do
    io.write_line(ctx, address)
end
