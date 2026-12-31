--!strict
-- verify.py stages this file beside agent.luau from examples/agent-runner.
-- Fixture adapter for the subset of the provider contract exercised by the peer.
local agent = require("./agent")
local task = require("@fino/task")

type Run = {
    handle: agent.Run,
    events: {agent.Event},
    settled: boolean,
    interrupting: boolean,
    acknowledged: boolean,
    nativeTurn: string?,
    operation: any,
    text: string,
}

type Session = {id: string, app: any, thread: string, active: Run?}

local function await(scope: task.Scope, ready: () -> boolean)
    while not ready() do
        scope.wait(0.002)
    end
end

local function response(scope: task.Scope, request: ((any, any) -> ()) -> ()): any
    local complete, problem, result = false, nil, nil
    request(function(err, value)
        problem, result, complete = err, value, true
    end)
    await(scope, function() return complete end)
    assert(problem == nil, problem and problem.message)
    return result
end

local function immutable(event: agent.Event): agent.Event
    table.freeze(event :: {})
    return event
end

local function exercise(scope: task.Scope, client: any, oneShotClient: any, work: string)
    local runs: {[string]: Run} = {}
    local nextRun, nextSession = 0, 0
    local oneShotOptions: any = nil
    local session: Session? = nil

    local function allocateRun(sessionId: string?): Run
        nextRun += 1
        local id = "run-" .. nextRun
        local run: Run = {
            handle = table.freeze({id = id, session_id = sessionId}),
            events = {immutable({kind = "started", run_id = id, sequence = 1})},
            settled = false,
            interrupting = false,
            acknowledged = false,
            nativeTurn = nil,
            operation = nil,
            text = "",
        }
        runs[id] = run
        return run
    end

    local function recordText(run: Run, text: string)
        run.text ..= text
        table.insert(run.events, immutable({
            kind = "text", run_id = run.handle.id, sequence = #run.events + 1, delta = text,
        }))
    end

    local function finish(run: Run, outcome: agent.Outcome)
        assert(not run.settled, "duplicate terminal event")
        table.freeze(outcome :: {})
        table.insert(run.events, immutable({
            kind = "finished", run_id = run.handle.id, sequence = #run.events + 1,
            outcome = outcome,
        }))
        run.settled = true
        local owner = session
        if owner and owner.active == run then
            owner.active = nil
        end
    end

    local function interruptTurn(owner: Session, run: Run, turnId: string)
        owner.app:turn_interrupt(owner.thread, turnId, function(err: any)
            assert(err == nil, err and err.message)
            run.acknowledged = true
        end)
    end

    local function startTurn(owner: Session, prompt: string): agent.Run
        local run = allocateRun(owner.id)
        owner.active = run
        owner.app:request("turn/start", {
            threadId = owner.thread, input = {{type = "text", text = prompt}},
        }, function(err: any, reply: any)
            if err then
                finish(run, {state = "failed", message = err.message})
                return
            end
            local turnId: string = reply.turn.id
            run.nativeTurn = turnId
            if run.interrupting then
                interruptTurn(owner, run, turnId)
            end
        end)
        return run.handle
    end

    local function snapshot(owner: Session): agent.Session
        return {
            id = owner.id,
            provider = "codex-fixture",
            active_run_id = if owner.active then owner.active.handle.id else nil,
        }
    end

    local provider: agent.Provider = {
        start = function(request: agent.Request): agent.Run
            local run = allocateRun(nil)
            local timeout = if request.timeout then math.ceil(request.timeout * 1000) else nil
            oneShotOptions = {timeout_ms = timeout}
            run.operation = oneShotClient:stream(request.prompt, oneShotOptions, {
                on_event = function(event: any)
                    local item = event.data.item
                    if event.type == "item.completed" and item.type == "agent_message" then
                        recordText(run, item.text)
                    end
                end,
                on_done = function(err: any, result: any)
                    if not err then
                        finish(run, {state = "succeeded", text = result.text})
                    elseif err.kind == "cancelled" then
                        finish(run, {state = "cancelled"})
                    else
                        finish(run, {state = "failed", message = err.message})
                    end
                end,
            })
            return run.handle
        end,
        spawn = function(request: agent.Request): (agent.Session, agent.Run)
            assert(session == nil, "fixture allows one resident session")
            local app = response(scope, function(done)
                client:app_server({}, done)
            end)
            local thread = response(scope, function(done)
                app:request("thread/start", {cwd = work, ephemeral = true}, done)
            end)
            nextSession += 1
            local owner: Session = {id = "session-" .. nextSession, app = app, thread = thread.thread.id, active = nil}
            session = owner

            app:subscribe(function(event: any)
                local active = owner.active
                if not active then
                    -- The synthetic peer sends only one terminal event per turn.
                    assert(event.type ~= "turn/completed", "terminal event without an active run")
                    return
                end
                local params = event.data.params
                if event.type == "item/completed" and params.turnId == active.nativeTurn then
                    recordText(active, params.item.text)
                elseif event.type == "turn/completed" and params.turn.id == active.nativeTurn then
                    if params.turn.status == "interrupted" then
                        finish(active, {state = "cancelled"})
                    else
                        assert(params.turn.status == "completed", "unexpected fixture turn status")
                        finish(active, {state = "succeeded", text = active.text})
                    end
                end
            end)
            local run = startTurn(owner, request.prompt)
            return snapshot(owner), run
        end,
        list_sessions = function(): {agent.Session}
            local owner = session
            return if owner then {snapshot(owner)} else {}
        end,
        follow_up = function(id: string, request: agent.Turn): agent.FollowUp
            local owner = session
            if not owner or owner.id ~= id then
                return {kind = "unknown_session"}
            end
            if owner.active then
                return {kind = "busy"}
            end
            return {kind = "started", run = startTurn(owner, request.prompt)}
        end,
        read_events = function(id: string, after: number): agent.EventPage
            local run = assert(runs[id], "unknown run")
            assert(after >= 0 and after <= #run.events and after % 1 == 0, "invalid cursor")
            local cursor = math.min(after + 8, #run.events)
            local page: {agent.Event} = {}
            for index = after + 1, cursor do
                table.insert(page, run.events[index])
            end
            return {events = page, cursor = cursor}
        end,
        interrupt = function(id: string): agent.Interrupt
            local run = runs[id]
            if not run then
                return "unknown_run"
            end
            if run.settled then
                return "settled"
            end
            if not run.interrupting then
                run.interrupting = true
                local owner, turnId = session, run.nativeTurn
                if run.operation then
                    run.operation:cancel()
                elseif owner and turnId then
                    interruptTurn(owner, run, turnId)
                end
            end
            return "requested"
        end,
        release = function(id: string): agent.Release
            local owner = session
            if not owner or owner.id ~= id then
                return "unknown_session"
            end
            if owner.active then
                return "busy"
            end
            local status = response(scope, function(done)
                owner.app:close(done)
            end)
            assert(status.exit_code == 0 and status.signal == 0, "resident must close without a signal")
            assert(not owner.app:is_alive(), "released resident still owns a child")
            session = nil
            return "released"
        end,
    }

    local connected = agent.connect({agent = provider})

    local function journal(id: string, after: number, kinds: {string}): {agent.Event}
        local page = connected.read_events(id, after)
        assert(#page.events == #kinds and page.cursor == after + #kinds, "unexpected journal page")
        for index, kind in ipairs(kinds) do
            local event = page.events[index]
            assert(event.run_id == id and event.sequence == after + index and event.kind == kind, "unexpected journal event")
        end
        return page.events
    end

    local resident, first = connected.spawn({prompt = "first turn"})
    local app = assert(session).app
    local pid = app.pid
    assert(first.session_id == resident.id and resident.active_run_id == first.id)
    journal(first.id, 0, {"started"})
    assert(connected.interrupt(first.id) == "requested")
    await(scope, function() return runs[first.id].acknowledged end)
    assert(connected.interrupt(first.id) == "requested")
    assert(connected.follow_up(resident.id, {prompt = "too early"}).kind == "busy")
    assert(connected.release(resident.id) == "busy")
    journal(first.id, 1, {})

    response(scope, function(done)
        app:request("fixture/settle", {}, done)
    end)
    local terminal = journal(first.id, 1, {"finished"})[1]
    assert(terminal.kind == "finished" and terminal.outcome.state == "cancelled")

    local follow = connected.follow_up(resident.id, {prompt = "follow-up"})
    assert(follow.kind == "started" and follow.run.id ~= first.id and follow.run.session_id == resident.id)
    assert(connected.list_sessions()[1].active_run_id == follow.run.id)
    assert(connected.interrupt(first.id) == "settled")
    local nextState = runs[follow.run.id]
    await(scope, function() return nextState.nativeTurn ~= nil end)
    response(scope, function(done)
        app:request("fixture/settle", {}, done)
    end)

    local finished = journal(follow.run.id, 0, {"started", "text", "finished"})
    local delta, result = finished[2], finished[3]
    assert(delta.kind == "text" and delta.delta == "second turn finished")
    assert(result.kind == "finished" and result.outcome.state == "succeeded")
    assert(result.outcome.text == delta.delta and app.pid == pid)
    journal(follow.run.id, 3, {})
    assert(connected.release(resident.id) == "released")

    local replayed = journal(first.id, 0, {"started", "finished"})[2]
    assert(replayed.kind == "finished" and replayed.outcome.state == "cancelled")
    journal(first.id, 2, {})

    local oneShot = connected.start({prompt = "one-shot after release", timeout = 2.5})
    assert(oneShot.session_id == nil)
    assert(oneShotOptions.timeout_ms == 2500, "the wrapper takes milliseconds")
    local oneShotState = runs[oneShot.id]
    await(scope, function() return oneShotState.settled end)
    local events = journal(oneShot.id, 0, {"started", "text", "text", "finished"})
    local progress, answer, done = events[2], events[3], events[4]
    assert(progress.kind == "text" and progress.delta == "working...")
    assert(answer.kind == "text" and answer.delta == "hello λ 🌱")
    assert(done.kind == "finished" and done.outcome.state == "succeeded")
    assert(done.outcome.text == answer.delta)
    journal(oneShot.id, 4, {})
end

return {exercise = exercise}
