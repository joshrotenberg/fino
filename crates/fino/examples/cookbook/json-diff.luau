--!strict
-- fino: script
-- List the keys that were added, removed or changed between two JSON files.
-- Key order and layout do not count. Array items are compared by position, counted from 0.
-- A key with a dot looks like a nested key.
-- Exits with 1 when there are differences, and 2 for wrong usage or a file that cannot be read or is not JSON.
-- Usage: fino json-diff.luau OLD NEW
-- Replaces: `diff <(jq -S . old.json) <(jq -S . new.json)` (Bash)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: json-diff.luau OLD NEW")
end

local function load(file: string): unknown
    -- A read also tells where a link leads, which fs.metadata does not.
    local read, text = pcall(fs.read, ctx, file)
    if not read then
        process.exit(ctx, 2, `cannot read {file}`)
    end
    -- Some Windows editors start a file with a byte order mark, which json.decode refuses.
    local ok, value = pcall(json.decode, (string.gsub(text, "^\xEF\xBB\xBF", "")))
    if not ok then
        return process.exit(ctx, 2, `{file}: {string.match(tostring(value), "[^\n]+")}`)
    end
    return value
end

local function show(value: unknown): string
    if type(value) == "table" then
        return if json.is_array(value) then "[...]" else "\{...}"
    end
    return json.encode(value)
end

local differences = 0
local function report(line: string)
    differences += 1
    io.write_line(ctx, line)
end

local function compare(path: string, old: unknown, new: unknown)
    if old == nil then
        report(`+ {path}: {show(new)}`)
    elseif new == nil then
        report(`- {path}: {show(old)}`)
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
        report(`~ {if path == "" then "document" else path}: {show(old)} -> {show(new)}`)
    end
end
compare("", load(argv[1]), load(argv[2]))
if differences > 0 then
    process.exit(ctx, 1)
end
