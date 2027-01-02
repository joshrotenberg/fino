--!strict
-- fino: script
-- Keep the JSON Lines records on stdin where a field has a value.
-- VALUE is compared with the text of a string, or with the JSON form of a number, true, false or null.
-- A byte order mark is dropped. An integer above 2^53 stops the script, because it cannot be decoded exactly.
-- Exits with 1 for a line that is not a JSON object, and 2 for wrong usage.
-- Usage: fino jsonl-filter.luau FIELD VALUE < events.jsonl
-- Replaces: `jq -c 'select(.level == "error")' events.jsonl` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: jsonl-filter.luau FIELD VALUE < events.jsonl")
end
local field, wanted = argv[1], argv[2]

local number = 0
for line in function() return io.read_line(ctx) end do
    number += 1
    if number == 1 then
        line = string.gsub(line, "^\xEF\xBB\xBF", "")
    end
    if string.match(line, "^%s*$") then
        continue
    end
    local ok, record = pcall(json.decode, line)
    if not ok then
        process.exit(ctx, 1, `line {number}: {string.match(tostring(record), "[^\n]+")}`)
    elseif type(record) ~= "table" or json.is_array(record) then
        process.exit(ctx, 1, `line {number}: expected a JSON object`)
    end
    local value = (record :: {[string]: unknown})[field]
    if value == nil or type(value) == "table" then
        continue
    end
    if (if type(value) == "string" then value else json.encode(value)) == wanted then
        -- Print the line as it came in, so key order and number format stay the same.
        io.write_line(ctx, line)
    end
end
