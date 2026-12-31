--!strict
local agent = require("../agent-runner/agent")

type RunState = {
    handle: agent.Run,
    prompt: string,
    events: {agent.Event},
    state: "running" | "interrupting" | "settled",
}
type SessionState = {id: string, active_run_id: string?}
export type Mock = {
    provider: agent.Provider,
    advance: (string) -> (),
}

local function snapshot(session: SessionState): agent.Session
    return {id = session.id, provider = "mock", active_run_id = session.active_run_id}
end

local function immutable(event: agent.Event): agent.Event
    table.freeze(event :: {})
    return event
end

local function new(): Mock
    local runs: {[string]: RunState} = {}
    local sessions: {[string]: SessionState} = {}
    local sessionOrder: {string} = {}
    local runCount = 0

    local function start(request: agent.Turn, session: SessionState?): agent.Run
        runCount += 1
        local id = "run-" .. runCount
        local handle = table.freeze({id = id, session_id = if session then session.id else nil})
        runs[id] = {
            handle = handle, prompt = request.prompt, state = "running",
            events = {immutable({kind = "started", run_id = id, sequence = 1})},
        }
        if session then
            session.active_run_id = id
        end
        return handle
    end

    local function finish(run: RunState, outcome: agent.Outcome)
        table.freeze(outcome :: {})
        table.insert(run.events, immutable({
            kind = "finished", run_id = run.handle.id, sequence = #run.events + 1,
            outcome = outcome,
        }))
        run.state = "settled"
        local sessionId = run.handle.session_id
        if sessionId then
            sessions[sessionId].active_run_id = nil
        end
    end

    local function advance(id: string)
        local run = assert(runs[id], "unknown mock run")
        assert(run.state ~= "settled", "cannot advance a settled mock run")
        if run.state == "interrupting" then
            finish(run, {state = "cancelled"})
        elseif run.prompt == "fixture:fail" then
            finish(run, {state = "failed", message = "mock provider failed the turn"})
        elseif #run.events == 1 then
            table.insert(run.events, immutable({
                kind = "text", run_id = id, sequence = 2, delta = "working on " .. run.prompt,
            }))
        elseif #run.events == 2 or #run.events == 3 then
            table.insert(run.events, immutable({
                kind = "tool", run_id = id, sequence = #run.events + 1,
                call_id = id .. "-tool", name = "fixture",
                phase = if #run.events == 2 then "started" else "completed",
            }))
        else
            finish(run, {state = "succeeded", text = "finished " .. run.prompt})
        end
    end

    return {
        advance = advance,
        provider = {
            start = function(request: agent.Request)
                return start(request, nil)
            end,
            spawn = function(request: agent.Request): (agent.Session, agent.Run)
                local id = "session-" .. (#sessionOrder + 1)
                local session: SessionState = {id = id}
                sessions[id] = session
                table.insert(sessionOrder, id)
                local run = start(request, session)
                return snapshot(session), run
            end,
            list_sessions = function(): {agent.Session}
                local result: {agent.Session} = {}
                for _, id in sessionOrder do
                    if sessions[id] then
                        table.insert(result, snapshot(sessions[id]))
                    end
                end
                return result
            end,
            follow_up = function(id: string, request: agent.Turn): agent.FollowUp
                local session = sessions[id]
                if not session then
                    return {kind = "unknown_session"}
                end
                if session.active_run_id then
                    return {kind = "busy"}
                end
                return {kind = "started", run = start(request, session)}
            end,
            read_events = function(id: string, after: number): agent.EventPage
                local run = assert(runs[id], "unknown mock run")
                assert(after == math.floor(after) and after >= 0 and after <= #run.events, "invalid cursor")
                local cursor = math.min(#run.events, after + 2)
                local events: {agent.Event} = {}
                for index = after + 1, cursor do
                    table.insert(events, run.events[index])
                end
                return {events = events, cursor = cursor}
            end,
            interrupt = function(id: string): agent.Interrupt
                local run = runs[id]
                if not run then
                    return "unknown_run"
                end
                if run.state == "settled" then
                    return "settled"
                end
                run.state = "interrupting"
                return "requested"
            end,
            release = function(id: string): agent.Release
                local session = sessions[id]
                if not session then
                    return "unknown_session"
                end
                if session.active_run_id then
                    return "busy"
                end
                sessions[id] = nil
                return "released"
            end,
        },
    }
end

return {new = new}
