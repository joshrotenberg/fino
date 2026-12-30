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

-- Stop at the JSON decoder's 16 MiB limit instead of buffering input it cannot accept.
local chunks: {string} = {}
local size = 0
local chunk = io.read(ctx, 16384)
while chunk ~= nil do
    size += #chunk
    assert(size <= 16 * 1024 * 1024, "input is larger than 16 MiB")
    table.insert(chunks, chunk)
    chunk = io.read(ctx, 16384)
end

local rows = json.decode(table.concat(chunks))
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
