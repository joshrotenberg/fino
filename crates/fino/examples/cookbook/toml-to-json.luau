--!strict
-- fino: script
-- Convert a TOML file to JSON. Dates become text.
-- An empty TOML list decodes to the same table as an empty section, so it is written as {} with a warning.
-- Exits with 1 when FILE cannot be read or converted, and 2 for wrong usage.
-- Usage: fino toml-to-json.luau FILE
-- Replaces: `python3 -c 'import json,sys,tomllib; print(json.dumps(tomllib.load(sys.stdin.buffer)))' < Cargo.toml` (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: toml-to-json.luau FILE") end
local file = argv[1]
local read, source = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local ok, document = pcall(toml.decode, source)
if not ok then
    local line, column, problem = string.match(tostring(document), "line (%d+), column (%d+): ([^\n]+)")
    process.exit(ctx, 1, if line then `{file}:{line}:{column}: {problem}` else `{file}: {document}`)
end

local empty: {string} = {}
local function find_empty(path: string, value: unknown)
    if type(value) ~= "table" then
        return
    elseif next(value) == nil then
        table.insert(empty, path)
    end
    for key, item in value :: {[any]: unknown} do
        local name = if type(key) == "number" then tostring(key - 1) else key
        find_empty(if path == "" then name else `{path}.{name}`, item)
    end
end
find_empty("", document)
table.sort(empty)
for _, path in empty do
    if path ~= "" then
        io.write_error_line(ctx, `warning: {path} is empty and is written as \{}, also when it is a list`)
    end
end
local encoded, text = pcall(json.encode, document)
if not encoded then
    process.exit(ctx, 1, `{file}: {string.match(tostring(text), "[^\n]+")}`)
end
io.write_line(ctx, text)
