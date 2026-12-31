--!strict
local agent = require("../agent-runner/agent")
local mock = require("./mock")

local function exercise(ctx: agent.Context, advance: (string) -> ()): string
    local client = agent.connect(ctx)
    local oneShot = client.start({prompt = "one-shot"})
    assert(oneShot.session_id == nil and #client.list_sessions() == 0)

    local session, active = client.spawn({prompt = "initial", profile = "fixture"})
    assert(active.session_id == session.id and session.active_run_id == active.id)
    local initial = client.read_events(active.id, 0)
    assert(initial.events[1].kind == "started" and initial.cursor == 1)
    assert(client.read_events(active.id, 0).cursor == initial.cursor)

    advance(active.id)
    local live = client.read_events(active.id, initial.cursor)
    local delta = live.events[1]
    assert(delta.kind == "text" and delta.delta == "working on initial")
    assert(delta.run_id == active.id and delta.sequence == live.cursor)
    assert(not pcall(client.read_events, active.id, live.cursor + 1))
    assert(not pcall(client.read_events, session.id, 0))
    assert(client.interrupt(session.id) == "unknown_run")
    assert(client.interrupt(active.id) == "requested")
    assert(client.interrupt(active.id) == "requested")
    assert(client.follow_up(session.id, {prompt = "too early"}).kind == "busy")
    assert(client.release(session.id) == "busy")
    assert(#client.read_events(active.id, live.cursor).events == 0)

    advance(active.id)
    local cancelled = client.read_events(active.id, live.cursor)
    local terminal = cancelled.events[1]
    assert(terminal.kind == "finished" and terminal.outcome.state == "cancelled")
    assert(#client.read_events(active.id, cancelled.cursor).events == 0)
    assert(client.list_sessions()[1].active_run_id == nil)

    local follow = client.follow_up(session.id, {prompt = "follow-up"})
    assert(follow.kind == "started")
    local nextRun = follow.run
    assert(nextRun.id ~= active.id and nextRun.session_id == session.id)
    assert(client.list_sessions()[1].active_run_id == nextRun.id)
    assert(client.interrupt(active.id) == "settled")

    for _ = 1, 4 do
        advance(nextRun.id)
        advance(oneShot.id)
    end
    local page = client.read_events(nextRun.id, 0)
    assert(page.cursor == 2 and page.events[2].kind == "text")
    local tools = client.read_events(nextRun.id, page.cursor)
    local before, after = tools.events[1], tools.events[2]
    assert(before.kind == "tool" and before.phase == "started")
    assert(after.kind == "tool" and after.phase == "completed" and after.call_id == before.call_id)
    local done = client.read_events(nextRun.id, tools.cursor).events[1]
    assert(done.kind == "finished" and done.outcome.state == "succeeded")

    -- Interrupting the resident run left the unrelated one-shot run untouched.
    local other = client.read_events(oneShot.id, 4).events[1]
    assert(other.kind == "finished" and other.outcome.state == "succeeded")
    assert(other.outcome.text == "finished one-shot")
    assert(client.release(session.id) == "released" and #client.list_sessions() == 0)
    assert(client.follow_up(session.id, {prompt = "closed"}).kind == "unknown_session")
    assert(client.read_events(active.id, live.cursor).events[1].kind == "finished")

    local failed = client.start({prompt = "fixture:fail"})
    advance(failed.id)
    local failure = client.read_events(failed.id, 1).events[1]
    assert(failure.kind == "finished" and failure.outcome.state == "failed")
    assert(failure.outcome.message == "mock provider failed the turn")
    assert(client.interrupt(failed.id) == "settled")
    return terminal.outcome.state .. " / " .. done.outcome.text .. " / " .. other.outcome.text
end

local function main(ctx: agent.Context)
    assert(ctx.agent == nil, "standard CLI context unexpectedly grants an agent provider")
    local connected, errorValue = pcall(agent.connect, ctx)
    assert(not connected and string.find(tostring(errorValue), "host does not provide an agent provider", 1, true))

    local fake = mock.new()
    print(exercise({agent = fake.provider}, fake.advance))
end

return {main = main, exercise = exercise}
