--!strict
-- fino: script
-- Bump the integer `build` key of a TOML file without rewriting the rest.
-- Usage: fino config-edit.luau FILE
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

local file = assert(argv[1], "usage: config-edit.luau FILE")
local text = ctx.fs.read(file)
local build = toml.decode(text).build
if type(build) ~= "number" or build % 1 ~= 0 or build < 0 or build >= 2 ^ 53 - 1 then
    error("build must be a non-negative top-level integer")
end
local nextBuild = string.format("%d", build + 1)

-- Change only the digits so comments, key order and other values stay as written.
local lines = string.split(text, "\n")
local edited = false
for index, line in lines do
    if string.match(line, "^%s*%[") then
        break
    end
    local prefix, digits, rest = string.match(line, "^(%s*build%s*=%s*)(%d+)(.*)$")
    local plain = rest ~= nil and (string.match(rest, "^%s*$") ~= nil or string.match(rest, "^%s*#") ~= nil)
    if prefix ~= nil and rest ~= nil and plain and tonumber(digits) == build then
        lines[index] = prefix .. nextBuild .. rest
        edited = true
        break
    end
end
local updated = table.concat(lines, "\n")
if not edited or toml.decode(updated).build ~= build + 1 then
    error("build must be written as plain decimal digits before the first table header")
end
fs.write(ctx, file, updated)
io["write-line"](ctx, string.format("%s: build %s", file, nextBuild))
