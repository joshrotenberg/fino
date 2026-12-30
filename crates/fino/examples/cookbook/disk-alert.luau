--!strict
-- fino: script
-- List filesystems that are more than LIMIT percent full, and fail when there are any.
-- Without MOUNT it checks all of them, except read-only images and devices that are always full.
-- Usage: fino disk-alert.luau LIMIT [MOUNT ...]
-- Replaces: `df -P | awk 'NR > 1 && $5+0 > 90 {print $6, $5; bad=1} END {exit bad}'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local limit = tonumber(argv[1]) or error("usage: disk-alert.luau LIMIT [MOUNT ...]")
assert(limit >= 0 and limit <= 100, "LIMIT must be a percentage from 0 to 100")
local mounts = table.move(argv, 2, #argv, 1, {})

local command = {"df", "-P", "--"}
table.move(mounts, 1, #mounts, #command + 1, command)
-- A network mount that does not answer would block df for ever.
local result = process.run(ctx, command, {timeout_ms = 30000})

local over = 0
for index, line in string.split(result.stdout or "", "\n") do
    if index == 1 or line == "" then
        continue
    end
    -- The device and the mount point can contain spaces, so find the numbers between them.
    local device, percent, mount = string.match(line, "^(.-)%s+%d+%s+%d+%s+%-?%d+%s+([%d-]+)%%?%s+(.+)$")
    if device == nil or percent == nil or mount == nil then
        error(`cannot read this line of df: {line}`, 0)
    end
    -- An empty filesystem has "-" here on Linux. macOS shows 100% for devfs and "map auto_home".
    local used = tonumber(percent) or 0
    local always_full = device == "devfs" or string.match(device, "^map ") or string.match(device, "^/dev/loop")
    if used > limit and (#mounts > 0 or not always_full) then
        over += 1
        io.write_line(ctx, `{used}% {mount}`)
    end
end
-- df can fail for one mount and still report the others, so this comes after the list.
if not result.success then
    error(`df failed: {result.stderr}`, 0)
elseif over > 0 then
    error(`{over} filesystems are over {limit}%`, 0)
end
io.write_line(ctx, `all filesystems are at or below {limit}%`)
