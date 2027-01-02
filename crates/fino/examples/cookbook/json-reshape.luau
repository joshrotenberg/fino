--!strict
-- fino: script
-- Read a JSON array of objects on stdin and keep the named fields.
-- Exits with 1 when the input is not an array of objects, and 2 for wrong usage.
-- Usage: fino json-reshape.luau FIELD [FIELD ...] < input.json
-- Replaces: `jq 'map({name, id})' rows.json` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv == 0 then process.exit(ctx, 2, "usage: json-reshape.luau FIELD [FIELD ...] < input.json") end

-- read_all stops at 16 MiB, which is also the limit of the JSON decoder.
local read, input = pcall(function() return io.read_all(ctx) end)
if not read then process.exit(ctx, 1, "cannot read stdin, which can hold 16 MiB at most") end
local parsed, rows = pcall(json.decode, input)
if not parsed then process.exit(ctx, 1, `{string.match(tostring(rows), "[^\n]+")}`) end
if not json.is_array(rows) then process.exit(ctx, 1, "input must be a JSON array") end

local kept = json.array()
for index, row in rows :: {{[string]: unknown}} do
    if type(row) ~= "table" or json.is_array(row) then
        process.exit(ctx, 1, string.format("row %d is not a JSON object", index))
    end
    local picked = {}
    for _, field in argv do
        picked[field] = row[field]
    end
    table.insert(kept, picked)
end
io.write_line(ctx, json.encode(kept))
