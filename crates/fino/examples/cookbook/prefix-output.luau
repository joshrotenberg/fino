--!strict
-- fino: script
-- Run programs together and put the name of each in front of its lines.
-- Ctrl-C stops all of them. When one fails, the others go on and the script fails at the end.
-- Exits with 1 when a program fails, and 2 for wrong usage.
-- Usage: fino prefix-output.luau NAME=COMMAND_LINE ...
-- Replaces: `npm run dev 2>&1 | sed 's/^/web: /' & cargo run 2>&1 | sed 's/^/api: /' & wait` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

if #argv == 0 then process.exit(ctx, 2, "usage: prefix-output.luau NAME=COMMAND_LINE ...") end
local programs: {{name: string, line: string}} = {}
for _, argument in argv do
    local name, line = string.match(argument, "^([^=]+)=(.+)$")
    if name == nil or line == nil then
        process.exit(ctx, 2, `"{argument}" is not NAME=COMMAND_LINE`)
        return -- so that the checker knows that the values below are not nil
    end
    table.insert(programs, {name = name, line = line})
end

local function relay(name: string, read: (number?) -> string?)
    local rest = ""
    for chunk in read do
        -- A chunk can end in the middle of a line. Keep that part for the next one.
        local lines = string.split(rest .. chunk, "\n")
        rest = table.remove(lines) or ""
        for _, line in lines do
            io.write_line(ctx, `{name}: {line}`)
        end
    end
    if rest ~= "" then
        io.write_line(ctx, `{name}: {rest}`)
    end
end

local failed: {string} = {}
task.scope(ctx, function(scope)
    for _, program in programs do
        scope.spawn(function()
            local child = process.spawn_shell(ctx, scope, "exec 2>&1\n" .. program.line)
            child.close_stdin()
            relay(program.name, child.read_stdout)
            local exit = child.wait()
            if not exit.success then
                table.insert(failed, `{program.name} (status {exit.status})`)
            end
        end)
    end
end)
if #failed > 0 then
    process.exit(ctx, 1, `failed: {table.concat(failed, ", ")}`)
end
