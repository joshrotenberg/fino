--!strict
-- fino: script
-- Run the named steps in a file and print how long each took, the slowest first.
-- A line in the file is `NAME: SHELL COMMAND`. Empty lines and lines that start with # are skipped.
-- The first step that fails ends the run.
-- Usage: fino slowest-steps.luau STEPS_FILE
-- Replaces: `time` before each line of a CI script, and reading the log (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local file = assert(argv[1], "usage: slowest-steps.luau STEPS_FILE")
type Step = {name: string, command: string, seconds: number}

-- Read every line first, so a mistake in the last one does not cost a whole run.
local steps: {Step} = {}
for number, line in fs.read_lines(ctx, file) do
    if string.find(line, "^%s*$") == nil and string.find(line, "^%s*#") == nil then
        local name, command = string.match(line, "^%s*([^:]-)%s*:%s*(.+)$")
        if name == nil or command == nil or name == "" then
            error(`{file}:{number}: expected NAME: SHELL COMMAND`, 0)
        end
        table.insert(steps, {name = name, command = command, seconds = 0})
    end
end
assert(#steps > 0, file .. " has no steps")

local done: {Step} = {}
local failure: string? = nil
for _, step in steps do
    local start = os.clock()
    local result = process.run(ctx, {"sh", "-c", step.command}, {stdout = "inherit", stderr = "inherit"})
    step.seconds = os.clock() - start
    table.insert(done, step)
    if not result.success then
        failure = `step {step.name} failed with status {result.status}`
        break
    end
end

table.sort(done, function(a: Step, b: Step)
    return a.seconds > b.seconds
end)
for _, step in done do
    io.write_line(ctx, string.format("%8.2f s  %s", step.seconds, step.name))
end
if failure ~= nil then
    error(failure, 0)
end
