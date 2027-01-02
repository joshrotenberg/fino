--!strict
-- fino: script
-- Bump the integer `build` key of a TOML file without rewriting the rest.
-- Exits with 1 when FILE cannot be read or has no build number to raise, and 2 for wrong usage.
-- Usage: fino config-edit.luau FILE
-- Replaces: `sed -i` over a config file, which can also change a key in another table (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

local file = argv[1] or process.exit(ctx, 2, "usage: config-edit.luau FILE")
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, current = pcall(toml.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(current), "[^\n]+")}`) end
local build = current.build
if type(build) ~= "number" or build % 1 ~= 0 or build < 0 or build >= 2 ^ 53 - 1 then
    process.exit(ctx, 1, "build must be a non-negative top-level integer")
    return -- so that the checker knows that build is a number
end
local nextBuild = string.format("%d", build + 1)

-- Change only the digits so comments, key order and other values stay as written.
-- A candidate line counts only if the decoded document then has the new top-level value,
-- which rules out a `build` key in another table or inside a multi-line string.
local lines = string.split(text, "\n")
local updated: string? = nil
for index, line in lines do
    local prefix, digits, rest = string.match(line, "^(%s*build%s*=%s*)(%d+)(.*)$")
    local plain = rest ~= nil and (string.match(rest, "^%s*$") ~= nil or string.match(rest, "^%s*#") ~= nil)
    if prefix ~= nil and rest ~= nil and plain and tonumber(digits) == build then
        lines[index] = prefix .. nextBuild .. rest
        local candidate = table.concat(lines, "\n")
        local ok, document = pcall(toml.decode, candidate)
        if ok and document.build == build + 1 then
            updated = candidate
            break
        end
        lines[index] = line
    end
end
if updated == nil then
    process.exit(ctx, 1, "build must be written as plain decimal digits on its own line")
    return -- so that the checker knows that updated is not nil
end
fs.write(ctx, file, updated)
io.write_line(ctx, string.format("%s: build %s", file, nextBuild))
