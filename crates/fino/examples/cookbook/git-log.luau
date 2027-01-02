--!strict
-- fino: script
-- Wrap an external command and reshape its output as JSON.
-- Exits with 1 when Git fails, and 2 for wrong usage.
-- Usage: fino git-log.luau [COUNT]
-- Replaces: `git log -5 --format=%h%x09%an%x09%s | jq -R 'split("\t")'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local count = tonumber(argv[1] or "5") or 0
if count < 1 or count % 1 ~= 0 or count == math.huge then
    process.exit(ctx, 2, "COUNT must be a positive whole number")
end

-- NUL separates fields and records, because it cannot appear in any of them.
local command = {"git", "log", "--no-show-signature", "--encoding=UTF-8", "-z", "-n", string.format("%d", count), "--format=%h%x00%an%x00%s"}
local result = process.run(ctx, command)
if not result.success then
    process.exit(ctx, 1, `git log failed: {string.match(result.stderr or "", "[^\n]*")}`)
end

local fields = string.split(result.stdout or "", "\0")
if fields[#fields] == "" then
    table.remove(fields)
end
if #fields % 3 ~= 0 then
    error("unexpected git log output")
end
local commits = json.array()
for index = 1, #fields, 3 do
    table.insert(commits, {hash = fields[index], author = fields[index + 1], subject = fields[index + 2]})
end
io.write_line(ctx, json.encode(commits))
