--!strict
-- fino: script
-- Run several checks, keep going after a failure, and end with a pass or fail table.
-- Each argument is one line of shell code. The checks get empty standard input.
-- Add `< /dev/null` in a `while read` loop, because the script takes some of the input that it finds.
-- Exits with 1 when a check fails, and 2 for wrong usage.
-- Usage: fino check-all.luau COMMAND_LINE ...
-- Replaces: `for c in "make lint" "make test"; do sh -c "$c" || bad=1; done; test -z "$bad"` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, checks = host.arguments(...)

if #checks == 0 then process.exit(ctx, 2, "usage: check-all.luau COMMAND_LINE ...") end

-- A Git hook has input that most checks do not want, so this is a note and not an error.
local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
if not ended or first ~= nil then
    io.write_error_line(ctx, "note: the checks do not get the standard input")
end

local rows: {string} = {}
local failed = 0
for _, check in checks do
    io.write_line(ctx, `== {check}`)
    -- Output goes straight to the terminal, so a slow check shows its progress.
    local result = process.shell(ctx, check, nil, {stdout = "inherit", stderr = "inherit"})
    if result.success then
        table.insert(rows, `pass  {check}`)
    else
        failed += 1
        table.insert(rows, `FAIL  {check} (status {result.status})`)
    end
end

io.write_line(ctx, "\n" .. table.concat(rows, "\n"))
if failed > 0 then
    process.exit(ctx, 1, `{failed} of {#checks} checks failed`)
end
