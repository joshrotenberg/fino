--!strict
-- fino: script
-- Print the unique e-mail addresses in a text file, sorted and in lower case.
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
local ADDRESS = [[[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+]]

local seen: {[string]: boolean} = {}
local addresses: {string} = {}
for number, line in fs.read_lines(ctx, file) do
    if utf8.len(line) == nil then
        error(`{file}:{number}: the text is not UTF-8`, 0)
    end
    -- regex.find takes at most 1 MiB, so cut the line into the runs of characters that an address
    -- can have. Only a run with an @ is worth a search.
    for rest in string.gmatch(line, "[%w._%%+@-]+") do
        while string.find(rest, "@", 1, true) do
            if #rest > 2 ^ 20 then
                error(`{file}:{number}: {#rest} characters without a space are too long to search`, 0)
            end
            local match = regex.find(ADDRESS, rest)
            if match == nil then
                break
            end
            local address = string.lower(match.text)
            if not seen[address] then
                seen[address] = true
                table.insert(addresses, address)
            end
            rest = string.sub(rest, match.finish + 1)
        end
    end
end
table.sort(addresses)
for _, address in addresses do
    io.write_line(ctx, address)
end
