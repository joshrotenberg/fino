--!strict
-- fino: script
-- Read a JSON array of objects on stdin and keep the named fields.
-- Usage: fino json-reshape.luau FIELD [FIELD ...] < input.json
-- Replaces: `jq 'map({name, id})' rows.json` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv == 0 then process.exit(ctx, 2, "usage: json-reshape.luau FIELD [FIELD ...] < input.json") end

-- read_all stops at 16 MiB, which is also the limit of the JSON decoder.
local rows = json.decode(io.read_all(ctx))
assert(json.is_array(rows), "input must be a JSON array")

local kept = json.array()
for index, row in rows :: {{[string]: unknown}} do
    if type(row) ~= "table" or json.is_array(row) then
        error(string.format("row %d is not a JSON object", index))
    end
    local picked = {}
    for _, field in argv do
        picked[field] = row[field]
    end
    table.insert(kept, picked)
end
io.write_line(ctx, json.encode(kept))
