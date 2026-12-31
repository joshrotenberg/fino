--!strict
-- fino: script
-- Claude Code and Codex side by side in Rex, one review job each.
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local task = require("@fino/task")
local rex = require("./rex")

local ctx, argv = host.arguments(...)
local directory = argv[1]
local subject = argv[2]
local limit = tonumber(argv[3] or "1800")
if directory == nil or subject == nil or subject == "" or limit == nil or #argv > 3 then
    error("usage: fino duo.luau DIRECTORY WHAT [SECONDS], where WHAT is such as 'the last commit'", 0)
end

-- Not claude.md: where case does not matter, that is a file of instructions.
local function answer(name: string): string
    return `{directory}/.duo/{name}-review.md`
end

local function job(name: string, aim: string): string
    return `Review {subject} for {aim}. Do not change any code. Write your findings to .duo/{name}-review.md.`
end

if fs.metadata(ctx, `{directory}/.duo`) == nil then
    fs.mkdir(ctx, `{directory}/.duo`)
end
for _, name in {"claude", "codex"} do
    -- An answer from an earlier run must not pass for a new one.
    if fs.metadata(ctx, answer(name)) ~= nil then
        fs.remove_file(ctx, answer(name))
    end
end

task.scope(ctx, function(scope)
    local session = rex.open(ctx, scope, {cwd = directory, command = {"claude", job("claude", "correctness")}})
    local other = session.split({cwd = directory, command = {"codex", job("codex", "missing tests")}})
    local names: {[string]: string} = {[session.first] = "claude", [other] = "codex"}
    local busy: {[string]: boolean} = {}
    io.write_line(ctx, `open in Rex: {session.id}`)

    local deadline = os.clock() + limit
    while next(names) ~= nil do
        local event = session.wait(math.max(0, deadline - os.clock()), function(event)
            if event.state == "working" then
                busy[event.block] = true
                return false
            end
            -- An agent is also idle before it starts, and after it is done.
            return names[event.block] ~= nil and (event.state ~= "idle" or busy[event.block] == true)
        end)
        if event == nil then
            for _, name in names do
                if fs.metadata(ctx, answer(name)) ~= nil then
                    io.write_line(ctx, `{name}: not finished in {limit} seconds. Its answer so far:`)
                    io.write_line(ctx, fs.read(ctx, answer(name)))
                else
                    io.write_line(ctx, `{name}: no answer in {limit} seconds`)
                end
            end
            break
        end
        local name = names[event.block]
        local found = fs.metadata(ctx, answer(name)) ~= nil
        if event.state ~= "blocked" then
            busy[event.block] = false
        end
        if event.state == "blocked" then
            io.write_line(ctx, `{name} needs you: {event.kind or "input"} {event.message or ""}`)
        elseif event.state == "exited" or found and event.state ~= "error" then
            names[event.block] = nil
            io.write_line(ctx, `{name}: {event.state}{if found then "" else ", and it wrote no answer"}`)
            if found then
                io.write_line(ctx, fs.read(ctx, answer(name)))
            end
        else
            -- It can go on, by itself or with your help.
            local message = if event.message ~= nil then `: {event.message}` else ""
            io.write_line(ctx, `{name}: {event.state}, and not finished{message}`)
        end
    end
    session.detach()
end)
