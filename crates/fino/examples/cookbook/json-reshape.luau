--!strict
-- fino: script
-- Read a JSON array of objects on stdin and keep the named fields.
-- Usage: fino json-reshape.luau FIELD [FIELD ...] < input.json
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local ctx, argv = host.arguments(...)

local chunks: {string} = {}
local chunk = io.read(ctx, 16384)
while chunk ~= nil do
    table.insert(chunks, chunk)
    chunk = io.read(ctx, 16384)
end

local rows = json.decode(table.concat(chunks))
assert(json.is_array(rows), "input must be a JSON array")

local kept = json.array()
for _, row in rows :: {{[string]: unknown}} do
    local picked = {}
    for _, field in argv do
        picked[field] = row[field]
    end
    table.insert(kept, picked)
end
io["write-line"](ctx, json.encode(kept))
