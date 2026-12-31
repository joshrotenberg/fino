--!strict
-- fino: script
-- Print the days and hours between two RFC 3339 times, such as 2026-01-02T03:04:05Z.
-- The second time defaults to now. The order of the two does not matter.
-- Usage: fino iso-age.luau TIME [TIME]
-- Replaces: `echo $(( ($(date -d "$2" +%s) - $(date -d "$1" +%s)) / 3600 ))` with GNU date (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local time = require("@fino/time")
local ctx, argv = host.arguments(...)

local function milliseconds(text: string): number
    -- Docker and Kubernetes write nanoseconds, and the parser takes at most three digits.
    local whole = string.gsub(text, "(%d%d:%d%d:%d%d)%.%d+", "%1")
    local ok, result = pcall(time.parse_rfc3339, whole)
    if not ok then
        local reason = string.match(tostring(result), "parse_rfc3339: ([^\n]*)") or "unknown format"
        process.exit(ctx, 2, `cannot read the time "{text}": {reason}`)
    end
    return result
end

local first = milliseconds(argv[1] or process.exit(ctx, 2, "usage: iso-age.luau TIME [TIME]"))
local second = if argv[2] ~= nil then milliseconds(argv[2]) else time.now()
local hours = math.abs(second - first) // (3600 * 1000)
io.write_line(ctx, `{hours // 24} days {hours % 24} hours`)
