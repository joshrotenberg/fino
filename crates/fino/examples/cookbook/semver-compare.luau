--!strict
-- fino: script
-- Compare two semantic versions, or sort the versions on standard input.
-- Exits with 2 for wrong usage and for text that is not a version.
-- Usage: fino semver-compare.luau VERSION VERSION
--        git tag | fino semver-compare.luau --sort
-- Replaces: `sort -V`, which puts 1.0.0-rc.1 after 1.0.0 (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

type Version = {text: string, parts: {string}}

local function parse(text: string): Version
    -- Build metadata after + does not count in a comparison.
    local version = string.gsub(text, "%+[%w%.%-]+$", "")
    local core, rest = string.match(version, "^v?(%d+%.%d+%.%d+)(.*)$")
    -- A release is newer than its pre-releases, and "~" sorts after every letter.
    local pre = if rest == "" then "~" else string.match(rest or "", "^%-([%w%.%-]+)$")
    local all = `.{core}.{pre}.` -- to find what the specification forbids: empty parts and numbers like 01
    if core == nil or pre == nil or string.find(all, "%.%.") or string.find(all, "%.0%d+%.") then
        return process.exit(ctx, 2, `{text} is not a semantic version such as 1.2.3 or 1.2.3-rc.1`)
    end
    return {text = text, parts = string.split(core .. "." .. pre, ".")}
end

-- Return -1, 0 or 1.
local function compare(a: Version, b: Version): number
    for index = 1, math.min(#a.parts, #b.parts) do
        local x, y = a.parts[index], b.parts[index]
        local xNumber, yNumber = string.find(x, "^%d+$") ~= nil, string.find(y, "^%d+$") ~= nil
        if xNumber ~= yNumber then
            return if xNumber then -1 else 1
        elseif xNumber and #x ~= #y then
            -- Comparing the length first keeps large numbers exact.
            return if #x < #y then -1 else 1
        elseif x ~= y then
            return if x < y then -1 else 1
        end
    end
    return math.sign(#a.parts - #b.parts)
end

if #argv == 1 and argv[1] == "--sort" then
    local versions: {Version} = {}
    for line in function() return io.read_line(ctx) end do
        table.insert(versions, parse(line))
    end
    table.sort(versions, function(a: Version, b: Version)
        local order = compare(a, b)
        return if order == 0 then a.text < b.text else order < 0
    end)
    for _, version in versions do
        io.write_line(ctx, version.text)
    end
elseif #argv == 2 then
    local order = compare(parse(argv[1]), parse(argv[2]))
    io.write_line(ctx, `{argv[1]} {if order == 0 then "=" elseif order < 0 then "<" else ">"} {argv[2]}`)
else
    process.exit(ctx, 2, "usage: semver-compare.luau VERSION VERSION | --sort")
end
