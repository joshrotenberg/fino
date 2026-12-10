--!strict
local agent = require("@fino/agent")
local mcp = require("@fino/mcp")
local task = require("@fino/task")
local clock = require("@fino/task-types")
local view = require("./session-view")
local due = require("./resident")

type Context = view.Context & clock.Context

local function observe(ctx: Context, run: due.Run, onFirstText: (() -> ())?): agent.Outcome
    local sawText = false
    while true do
        for _, event in run.read_events() do
            if event.kind == "text" then
                ctx.io["write-line"]("live " .. event.delta)
                if onFirstText and not sawText then
                    sawText = true
                    onFirstText()
                end
            elseif event.kind == "finished" then
                assert(not onFirstText or sawText, "Due run finished before live text was observed")
                return event.outcome
            end
        end
        ctx.task.wait_until(ctx.task.now() + 0.025)
    end
end

local function main(ctx: Context, argv: mcp.Args)
    assert(#argv == 2 or #argv == 3, "expected DUE DIRECTORY [claude|codex]")
    local provider = argv[3] or "claude"
    assert(provider == "claude" or provider == "codex", "expected provider claude or codex")
    local options = {command = argv[1], args = {"mcp", "--cwd", argv[2]}}
    local settings: mcp.Settings = {timeout_ms = 12000}
    task.with_timeout(ctx, 45, function()
        mcp.with_stdio(ctx, options, function(client: mcp.Client): boolean
            local sessions = due.discover(client)
            ctx.io["write-line"](`discovered {#sessions} session(s)`)
            local worker = due.spawn(client, provider, {prompt = "Write a long numbered list of kinds of trees, one per line.",
                timeout_ms = 20000})
            local nextTurn = {prompt = "Reply with just: fino-due-follow-up", timeout_ms = 20000}
            local first = observe(ctx, worker.first, function()
                assert(worker.first.interrupt() == "requested", "Due run settled before cancellation")
                local pending, reason = worker.follow_up(nextTurn)
                assert(pending == nil and reason == "busy", "Due accepted a follow-up before settlement")
            end)
            assert(first.state == "cancelled", "expected the first Due run to be cancelled, got " .. first.state)
            ctx.io["write-line"](first.state .. " first run")

            local followUp = assert(worker.follow_up(nextTurn))
            assert(followUp.reference.session_id == worker.first.reference.session_id, "Due opened another session")
            assert(followUp.reference.id ~= worker.first.reference.id, "Due reused a run reference")
            assert(worker.first.interrupt() == "settled", "old run is still active")
            local result = observe(ctx, followUp)
            assert(result.state == "succeeded", "Due follow-up failed: " .. result.state)
            assert(worker.release() == "released", "Due session is still active")
            ctx.io["write-line"]("released session: " .. result.text)
            return true
        end, settings)
    end)
end

return {main = main}
