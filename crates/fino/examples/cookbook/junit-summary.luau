--!strict
-- fino: script
-- List failed tests and the total time from `go test -json`, and fail when any failed.
-- Usage: go test -json ./... | fino junit-summary.luau
-- Replaces: `jq -r 'select(.Action == "fail" and .Test) | .Package + " " + .Test'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local ctx = host.arguments(...)

type Event = {Action: string, Package: string?, Test: string?, Elapsed: number?}

local counts: {[string]: number} = {pass = 0, fail = 0, skip = 0}
local failedPackages: {[string]: boolean} = {}
local seconds, problems, finished = 0, 0, 0
local number = 0
for line in function() return io.read_line(ctx) end do
    number += 1
    if line == "" then
        continue
    end
    local ok, decoded = pcall(json.decode, line)
    if not ok or type(decoded) ~= "table" then
        error(`line {number} is not a JSON event: {line}`)
    end
    local event = decoded :: Event
    local name, test = event.Package, event.Test
    -- Other actions, such as "run" and "output", do not end a test.
    if name == nil or counts[event.Action] == nil then
        continue
    end
    if test ~= nil then
        counts[event.Action] += 1
        if event.Action == "fail" then
            failedPackages[name] = true
            io.write_line(ctx, string.format("FAIL %s %s (%.2fs)", name, test, event.Elapsed or 0))
        end
    else
        finished += 1
        seconds += event.Elapsed or 0
        -- A package that fails without a failed test did not build, or it crashed.
        if event.Action == "fail" and not failedPackages[name] then
            problems += 1
            io.write_line(ctx, `FAIL {name} (no test result)`)
        end
    end
end

if finished == 0 then
    error("no finished package on standard input, expected the output of go test -json")
end
io.write_line(ctx, string.format(
    "%d passed, %d failed, %d skipped in %.2fs", counts.pass, counts.fail, counts.skip, seconds
))
if counts.fail + problems > 0 then
    error(`{counts.fail} tests and {problems} packages failed`)
end
