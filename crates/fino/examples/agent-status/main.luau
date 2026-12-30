--!strict
-- fino: script
-- Runs a program in its own terminal and prints each status that it reports.
-- Stops the program when it is done, has failed or needs an answer.
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local status = require("./status")

local ctx, argv = host.arguments(...)
local limit = tonumber(argv[1] or "")
assert(limit and limit > 0 and #argv >= 2, "usage: fino main.luau SECONDS PROGRAM [ARG ...]")
local command = table.move(argv, 2, #argv, 1, {})

local function show(...: string)
    io.write_line(ctx, table.concat({...}, "\t"))
end

-- The program can exit right after a question. Its exit is what counts then.
local function answer(terminal: process.Pty, reply: string)
    pcall(terminal.write, reply)
end

local SETTLED = {done = true, error = true, blocked = true}

task.scope(ctx, function(scope)
    local terminal = process.spawn_pty(ctx, scope, command, {rows = 40, columns = 120})
    local reported = false
    scope.delay(limit, function()
        show("timeout", if reported then "" else "no status reported")
        scope.cancel()
    end)
    local decode = status.decoder()
    for chunk in terminal.read do
        for _, event in decode(chunk) do
            if event.type == "status_query" then
                answer(terminal, status.STATUS_REPLY)
            elseif event.type == "attributes_query" then
                answer(terminal, status.ATTRIBUTES_REPLY)
            elseif event.type == "report" then
                reported = true
                show(event.state, event.id, event.kind or "", event.msg or "")
                -- Reports with an id are about a subtask. The program goes on.
                if event.id == "" and SETTLED[event.state] then
                    scope.cancel()
                    return
                end
            end
        end
    end
    show("exited", tostring(terminal.wait().status), if reported then "" else "no status reported")
    scope.cancel()
end)
