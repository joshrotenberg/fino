--!strict
-- fino: script
-- Check that a TOML, YAML or JSON file has the keys it needs with the right types, and list every problem.
-- TYPE is string, number, integer, boolean, array or table. Write a nested key as server.port.
-- Usage: fino config-validate.luau FILE KEY:TYPE [KEY:TYPE ...]
-- Replaces: a script with `tomllib` and a row of `isinstance` checks (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")
local ctx, argv = host.arguments(...)

if #argv < 2 then
    error("usage: config-validate.luau FILE KEY:TYPE [KEY:TYPE ...]", 0)
end
local file = argv[1]
local decoders: {[string]: (string) -> unknown} = {
    toml = toml.decode, json = json.decode, yaml = yaml.decode, yml = yaml.decode,
}
local decode = decoders[string.match(file, "%.(%w+)$") or ""] or error(`{file}: expected a .toml, .yaml, .yml or .json file`, 0)
-- Some Windows editors start a file with a byte order mark, which json.decode refuses.
local ok, document = pcall(decode, (string.gsub(fs.read(ctx, file), "^\xEF\xBB\xBF", "")))
if not ok then
    error(`{file}: {string.match(tostring(document), "[^\n]+")}`, 0)
end

local function has_type(value: unknown, wanted: string): boolean
    if wanted == "integer" then
        return type(value) == "number" and value % 1 == 0
    elseif wanted == "array" or wanted == "table" then
        -- TOML and YAML decode an empty list and an empty table to the same value, so accept both.
        local either = type(value) == "table" and next(value) == nil and decode ~= json.decode
        return type(value) == "table" and value ~= yaml.null and (either or json.is_array(value) == (wanted == "array"))
    end
    return type(value) == wanted
end

local problems = 0
for index = 2, #argv do
    local key, wanted = string.match(argv[index], "^(.+):(%l+)$")
    if key == nil or wanted == nil or not table.find({"string", "number", "integer", "boolean", "array", "table"}, wanted) then
        error(`{argv[index]}: expected KEY:TYPE with the type string, number, integer, boolean, array or table`, 0)
    end
    local value: unknown = document
    for _, name in string.split(key, ".") do
        value = if type(value) == "table" and value ~= yaml.null then (value :: {[string]: unknown})[name] else nil
    end
    if value == nil or not has_type(value, wanted) then
        problems += 1
        io.write_line(ctx, `{file}: {key} {if value == nil then "is missing" else `must be of type {wanted}`}`)
    end
end
if problems > 0 then
    error(`{file}: {problems} of {#argv - 1} checks failed`, 0)
end
io.write_line(ctx, `{file}: {#argv - 1} keys are fine`)
