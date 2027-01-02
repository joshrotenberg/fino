--!strict
-- fino: script
-- Check that a TOML, YAML or JSON file has the keys it needs with the right types, and list every problem.
-- TYPE is string, number, integer, boolean, array or table. Write a nested key as server.port.
-- Exits with 1 when a check fails or the file has a syntax error, and 2 for wrong usage or a file
-- that cannot be read.
-- Usage: fino config-validate.luau FILE KEY:TYPE [KEY:TYPE ...]
-- Replaces: a script with `tomllib` and a row of `isinstance` checks (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")
local ctx, argv = host.arguments(...)

if #argv < 2 then
    process.exit(ctx, 2, "usage: config-validate.luau FILE KEY:TYPE [KEY:TYPE ...]")
end
local file = argv[1]
local decoders: {[string]: (string) -> unknown} = {
    toml = toml.decode, json = json.decode, yaml = yaml.decode, yml = yaml.decode,
}
local decode = decoders[string.match(file, "%.(%w+)$") or ""] or process.exit(ctx, 2, `{file}: expected a .toml, .yaml, .yml or .json file`)
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 2, `cannot read {file}`) end
-- Some Windows editors start a file with a byte order mark, which json.decode refuses.
local ok, document = pcall(decode, (string.gsub(text, "^\xEF\xBB\xBF", "")))
if not ok then
    process.exit(ctx, 1, `{file}: {string.match(tostring(document), "[^\n]+")}`)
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
        process.exit(ctx, 2, `{argv[index]}: expected KEY:TYPE with the type string, number, integer, boolean, array or table`)
        return -- so that the checker knows that the values below are not nil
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
    process.exit(ctx, 1, `{file}: {problems} of {#argv - 1} checks failed`)
end
io.write_line(ctx, `{file}: {#argv - 1} keys are fine`)
