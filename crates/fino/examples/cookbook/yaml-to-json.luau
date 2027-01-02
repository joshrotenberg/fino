--!strict
-- fino: script
-- Convert a YAML file to JSON, and name the line of a syntax error.
-- An empty YAML list decodes to the same table as an empty map, so it is written as {} with a warning.
-- `yes`, `no`, `on` and `off` stay text and 010 is 10, where PyYAML gives booleans and 8.
-- Exits with 1 when FILE cannot be read or converted, and 2 for wrong usage.
-- Usage: fino yaml-to-json.luau FILE
-- Replaces: `python3 -c 'import json,sys,yaml; print(json.dumps(yaml.safe_load(sys.stdin)))' < ci.yml` (Python with PyYAML)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local yaml = require("@fino/yaml")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: yaml-to-json.luau FILE") end
local file = argv[1]
local read, source = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local ok, document = pcall(yaml.decode, source)
if not ok then
    local line, column, problem = string.match(tostring(document), "line (%d+), column (%d+): ([^\n]+)")
    process.exit(ctx, 1, if line then `{file}:{line}:{column}: {problem}` else `{file}: {document}`)
end

local empty: {string} = {}
-- yaml.null is a table of its own, which json.encode would write as {"kind":"null"}.
local function convert(path: string, value: unknown): unknown
    if value == yaml.null then
        return json.null
    elseif type(value) ~= "table" then
        return value
    elseif next(value) == nil then
        table.insert(empty, if path == "" then "the document" else path)
    end
    local converted: {[any]: unknown} = {}
    for key, item in value :: {[any]: unknown} do
        local name = if type(key) == "number" then tostring(key - 1) else key
        converted[key] = convert(if path == "" then name else `{path}.{name}`, item)
    end
    return converted
end
local converted = convert("", document)
table.sort(empty)
for _, path in empty do
    io.write_error_line(ctx, `warning: {path} is empty and is written as \{}, also when it is a list`)
end
io.write_line(ctx, json.encode(converted))
