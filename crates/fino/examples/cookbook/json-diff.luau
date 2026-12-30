--!strict
-- fino: script
-- List the keys that were added, removed or changed between two JSON files.
-- Key order and layout do not count. Array items are compared by position, counted from 0.
-- A key with a dot looks like a nested key. Unlike diff, the script succeeds when there are differences.
-- Usage: fino json-diff.luau OLD NEW
-- Replaces: `diff <(jq -S . old.json) <(jq -S . new.json)` (Bash)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    error("usage: json-diff.luau OLD NEW", 0)
end

local function load(file: string): unknown
    -- Some Windows editors start a file with a byte order mark, which json.decode refuses.
    local ok, value = pcall(json.decode, (string.gsub(fs.read(ctx, file), "^\xEF\xBB\xBF", "")))
    if not ok then
        error(`{file}: {string.match(tostring(value), "[^\n]+")}`, 0)
    end
    return value
end

local function show(value: unknown): string
    if type(value) == "table" then
        return if json.is_array(value) then "[...]" else "\{...}"
    end
    return json.encode(value)
end

local function compare(path: string, old: unknown, new: unknown)
    if old == nil then
        io.write_line(ctx, `+ {path}: {show(new)}`)
    elseif new == nil then
        io.write_line(ctx, `- {path}: {show(old)}`)
    elseif type(old) == "table" and type(new) == "table" and json.is_array(old) == json.is_array(new) then
        local before, after = old :: {[any]: unknown}, new :: {[any]: unknown}
        local keys: {any} = {}
        for key in before do
            table.insert(keys, key)
        end
        for key in after do
            if before[key] == nil then
                table.insert(keys, key)
            end
        end
        -- One pair of tables has only numbers or only strings as keys, so they can be sorted.
        table.sort(keys)
        for _, key in keys do
            local name = if type(key) == "number" then tostring(key - 1) else key
            compare(if path == "" then name else `{path}.{name}`, before[key], after[key])
        end
    elseif old ~= new then
        io.write_line(ctx, `~ {if path == "" then "document" else path}: {show(old)} -> {show(new)}`)
    end
end
compare("", load(argv[1]), load(argv[2]))
