--!strict
-- fino: script
-- Convert a YAML file to JSON, and name the line of a syntax error.
-- `yes`, `no`, `on` and `off` stay text and 010 is 10, where PyYAML gives booleans and 8.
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
local ok, document = pcall(yaml.decode, fs.read(ctx, file))
if not ok then
    local line, column, problem = string.match(tostring(document), "line (%d+), column (%d+): ([^\n]+)")
    error(if line then `{file}:{line}:{column}: {problem}` else `{file}: {document}`, 0)
end

-- yaml.null is a table of its own, which json.encode would write as {"kind":"null"}.
local function convert(value: unknown): unknown
    if value == yaml.null then
        return json.null
    elseif type(value) ~= "table" or next(value) == nil then
        return value -- an empty table itself, which knows whether it is a list
    end
    local converted: {[any]: unknown} = {}
    for key, item in value :: {[any]: unknown} do
        converted[key] = convert(item)
    end
    return converted
end
io.write_line(ctx, json.encode(convert(document)))
