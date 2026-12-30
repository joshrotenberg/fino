--!strict
-- fino: script
-- Merge an override JSON file into a base file and print the result.
-- Objects are merged key by key. Any other value, a list included, replaces the one in the base.
-- Usage: fino json-merge.luau BASE OVERRIDE > merged.json
-- Replaces: `jq -s '.[0] * .[1]' base.json override.json` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: json-merge.luau BASE OVERRIDE")
end

type Object = {[string]: unknown}

local function is_object(value: unknown): boolean
    return type(value) == "table" and not json.is_array(value)
end

local function load(file: string): Object
    -- Some Windows editors start a file with a byte order mark, which json.decode refuses.
    local ok, value = pcall(json.decode, (string.gsub(fs.read(ctx, file), "^\xEF\xBB\xBF", "")))
    if not ok then
        error(`{file}: {string.match(tostring(value), "[^\n]+")}`, 0)
    elseif not is_object(value) then
        error(`{file}: the document must be a JSON object`, 0)
    end
    return value :: Object
end

local function merge(base: Object, override: Object)
    for key, value in override do
        local current = base[key]
        if is_object(current) and is_object(value) then
            merge(current :: Object, value :: Object)
        else
            base[key] = value
        end
    end
end

local merged = load(argv[1])
merge(merged, load(argv[2]))
io.write_line(ctx, json.encode(merged))
