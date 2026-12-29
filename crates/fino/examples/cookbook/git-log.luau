--!strict
-- fino: script
-- Wrap an external command and reshape its output as JSON.
-- Usage: fino git-log.luau [COUNT]
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local count = tonumber(argv[1] or "5")
assert(count ~= nil and count >= 1, "COUNT must be a positive number")

local result = process.run(ctx, {"git", "log", "-n", tostring(count), "--format=%h%x09%an%x09%s"})
if not result.success then
    error("git log failed: " .. (result.stderr or ""))
end

local commits = json.array()
for line in string.gmatch(result.stdout or "", "[^\n]+") do
    local parts = string.split(line, "\t")
    table.insert(commits, {hash = parts[1], author = parts[2], subject = parts[3]})
end
io["write-line"](ctx, json.encode(commits))
