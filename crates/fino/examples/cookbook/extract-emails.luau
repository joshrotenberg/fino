--!strict
-- fino: script
-- Print the unique e-mail addresses in a text file, sorted and in lower case.
-- Usage: fino extract-emails.luau FILE
-- Replaces: `grep -oE '[[:alnum:]._%+-]+@[[:alnum:]-]+(\.[[:alnum:]-]+)+' notes.txt | tr A-Z a-z | sort -u` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local regex = require("@fino/regex")
local ctx, argv = host.arguments(...)

local file = argv[1] or error("usage: extract-emails.luau FILE", 0)
-- Good enough to find addresses in text. It does not cover every address that RFC 5322 allows.
local ADDRESS = [[[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+]]

local seen: {[string]: boolean} = {}
local addresses: {string} = {}
for number, line in fs.read_lines(ctx, file) do
    if utf8.len(line) == nil then
        error(`{file}:{number}: the text is not UTF-8`, 0)
    end
    local rest = line
    local match = regex.find(ADDRESS, rest)
    while match do
        local address = string.lower(match.text)
        if not seen[address] then
            seen[address] = true
            table.insert(addresses, address)
        end
        rest = string.sub(rest, match.finish + 1)
        match = regex.find(ADDRESS, rest)
    end
end
table.sort(addresses)
for _, address in addresses do
    io.write_line(ctx, address)
end
