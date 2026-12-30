--!strict
-- fino: script
-- List failed tests and the total time from `go test -json`, and fail when any failed.
-- Exits with 1 when a test or package failed or has no result, and 2 for input in another format.
-- Usage: go test -json ./... | fino junit-summary.luau
-- Replaces: `jq -r 'select(.Action == "fail" and .Test) | .Package + " " + .Test'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx = host.arguments(...)

type Event = {Action: string, Package: string?, Test: string?, Elapsed: number?}
local counts: {[string]: number} = {pass = 0, fail = 0, skip = 0}
local failedPackages: {[string]: boolean}, running: {[string]: boolean} = {}, {}
local seconds, problems, finished, number = 0, 0, 0, 0
for line in function() return io.read_line(ctx) end do
    number += 1
    local ok, decoded = pcall(json.decode, if line == "" then "{}" else line)
    if not ok or type(decoded) ~= "table" then
        process.exit(ctx, 2, `line {number} is not a JSON event: {line}`)
    end
    local event = decoded :: Event
    local name, test = event.Package or "", event.Test
    running[name] = name ~= "" and (test ~= nil or counts[event.Action] == nil)
    -- Other actions, such as "run" and "output", do not end a test.
    if name == "" or counts[event.Action] == nil then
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
local unfinished: {string} = {}
for name, active in running do
    if active then
        table.insert(unfinished, name)
    end
end
table.sort(unfinished)
if #unfinished > 0 then
    process.exit(ctx, 1, `the test run was cut off, no result for {table.concat(unfinished, ", ")}`)
elseif finished == 0 then
    process.exit(ctx, 2, "no finished package on standard input, expected the output of go test -json")
end
local totals = "%d passed, %d failed, %d skipped in %.2fs"
io.write_line(ctx, string.format(totals, counts.pass, counts.fail, counts.skip, seconds))
if counts.fail + problems > 0 then
    process.exit(ctx, 1, `{counts.fail} tests and {problems} packages failed`)
end
