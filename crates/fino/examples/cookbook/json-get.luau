--!strict
-- fino: script
-- Print the value at a path such as items.0.name in a JSON file.
-- Text is printed without quotes. Other values are printed as JSON. Array positions start at 0.
-- A key that contains a dot cannot be reached.
-- Exits with 1 when there is nothing at the path, and 2 for wrong usage or a file that cannot be read or is not JSON.
-- Usage: fino json-get.luau FILE PATH
-- Replaces: `jq -r '.items[0].name' order.json` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: json-get.luau FILE PATH")
end
local file, path = argv[1], argv[2]
-- A read also tells where a link leads, which fs.metadata does not.
local read, text = pcall(fs.read, ctx, file)
if not read then
    process.exit(ctx, 2, `cannot read {file}`)
end

-- Some Windows editors start a file with a byte order mark, which json.decode refuses.
local ok, value = pcall(json.decode, (string.gsub(text, "^\xEF\xBB\xBF", "")))
if not ok then
    process.exit(ctx, 2, `{file}: {string.match(tostring(value), "[^\n]+")}`)
end

local walked: {string} = {}
for _, key in string.split(path, ".") do
    table.insert(walked, key)
    local found: unknown = nil
    if json.is_array(value) then
        local position = if string.match(key, "^%d+$") then tonumber(key) else nil
        if position ~= nil then
            found = (value :: {unknown})[position + 1]
        end
    elseif type(value) == "table" then
        found = (value :: {[string]: unknown})[key]
    end
    -- A JSON null is json.null here, so nil always means that the path is wrong.
    if found == nil then
        process.exit(ctx, 1, `{file}: nothing at {table.concat(walked, ".")}`)
    end
    value = found
end
io.write_line(ctx, if type(value) == "string" then value else json.encode(value))
