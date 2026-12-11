--!nonstrict
local compat = require("./compat")
local wrapperPackage = require("./package")
local residentAgent = require("./resident-agent")
local json = require("@fino/json")
local task = require("@fino/task")
local host = require("@fino/host")

local SIGTERM = 15
local SIGKILL = 9
local TIMER_TOLERANCE_MS = 25

local function await(controls, ready)
    while not ready() do
        controls.wait(0.002)
    end
end
local function settle(scope, start)
    local done, failure, result = false, nil, nil
    local op = start(function(err, value)
        failure, result, done = err, value, true
    end)
    await(scope, function() return done end)
    if op and op.done ~= nil then assert(op.done) end
    return result, failure, op
end
local function message(err)
    if not err then return nil end
    return err.kind .. " " .. err.message
end

local function exercise(ctx: host.Context, args: host.Args): string
    local python, work = args[1], args[2]
    assert(python and work, "expected the Python executable and staged fixture directory")
    local stats = {spawned = 0, reaped = 0, writable_retries = 0, termSentAt = {}}
    local function open(scope)
        local import = wrapperPackage.load(compat.bind(ctx, scope, python, work, stats))
        local wrapper = import("codex_wrapper")
        return wrapper, import
    end

    local function newClient(wrapper, fixture, env, extra)
        local config = {
            binary = work .. "/" .. fixture, cwd = work, timeout_ms = 3000,
            close_timeout_ms = 500, kill_grace_ms = 50, clear_env = true,
            env = {FAKE_PROVIDER = "codex"},
        }
        for key, value in pairs(env or {}) do config.env[key] = value end
        for key, value in pairs(extra or {}) do config[key] = value end
        local client, failure = wrapper.new(config)
        assert(client, failure and failure.message)
        return client
    end

    task.with_timeout(ctx, 15, function()
        task.scope(ctx, function(scope)
            local wrapper, import = open(scope)
            local runtime = import("codex_wrapper.runtime").load()
            local sample = runtime.json.decode('{"a":[],"o":{},"n":null}')
            assert(runtime.json.is_object(sample) and runtime.json.is_object(sample.o) and not runtime.json.is_object(sample.a))
            assert(runtime.json.encode(sample.a) == "[]" and runtime.json.encode(sample.o) == "{}" and sample.n == json.null)
            assert(not pcall(runtime.json.decode, "{} trailing"))
            local client = newClient(wrapper, "fake-cli.py", {FAKE_STREAM_STDERR = "1"})
            local finished, failure, result, events, nativeNull, errors = false, nil, nil, {}, nil, ""
            local op = client:stream("probe input", {}, {
                on_event = function(event)
                    table.insert(events, event.type)
                    if event.type == "turn.completed" then
                        nativeNull = event.data.unknown_null
                    end
                end,
                on_stderr = function(chunk) errors ..= chunk end,
                on_done = function(err, value)
                    failure, result, finished = err, value, true
                end,
            })
            assert(not op.done)
            await(scope, function() return finished end)
            assert(not failure, failure and (failure.kind .. " " .. failure.message))
            assert(op.done and result.text == "hello λ 🌱" and result.thread_id == "thread-test", json.encode(result))
            assert(events[1] == "thread.started" and events[#events] == "turn.completed" and nativeNull == json.null)
            assert(errors == "synthetic stream stderr\n" and stats.reaped == 1)
            assert(#events == 7)
            print("Streaming: 7 events, Unicode, stderr and JSON null")
            local _, syncError = client:exec_sync("sync probe", {})
            assert(syncError and syncError.kind == "unsupported")
        end)
        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            local client = newClient(wrapper, "fake-cli.py", {FAKE_SCENARIO = "capture"})
            local session = assert(client:session({history_limit = 2}))
            local first, failure = settle(scope, function(done)
                return session:send("first marker", {}, done)
            end)
            assert(not failure, message(failure))
            assert(session:id() == "thread-test" and first.thread_id == session:id())
            local prompt = string.rep("probe-λ-", 32768)
            local before = stats.writable_retries
            local second, error2 = settle(scope, function(done)
                return session:send(prompt, {}, done)
            end)
            assert(not error2, message(error2))
            local observed = json.decode(second.text)
            local resume = nil
            for index, flag in ipairs(observed.argv) do
                if flag == "--" then resume = observed.argv[index + 1] end
            end
            assert(observed.prompt == prompt and resume == session:id())
            assert(session:turn_count() == 2 and #session:history() == 2 and not session:busy())
            assert(stats.writable_retries > before, "the fixture did not exercise backpressure")
            print("Resume: same native ID, exact stdin bytes under backpressure")
        end)

        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            local stuck = {FAKE_SESSION_HANG = "1"}
            local client = newClient(wrapper, "fake-cli.py", stuck)
            local ready, finished, failure = false, false, nil
            local before = stats.reaped
            local op = client:stream("cancel", {}, {
                on_event = function(event) if event.type == "thread.started" then ready = true end end,
                on_done = function(err) failure, finished = err, true end,
            })
            await(scope, function() return ready end)
            assert(not op.done and op:cancel())
            await(scope, function() return finished end)
            assert(op.done and failure and failure.kind == "cancelled", message(failure))
            assert(failure.signal == SIGTERM and stats.reaped == before + 1, "SIGTERM must settle the cancelled child")

            local timeoutMs = 150
            local timeout = newClient(wrapper, "fake-cli.py", stuck, {timeout_ms = timeoutMs})
            local started = ctx.task.now()
            local _, timeoutError, timedOut = settle(scope, function(done)
                return timeout:exec("timeout", {}, done)
            end)
            assert(timeoutError and timeoutError.kind == "timeout", message(timeoutError))
            local termAt = assert(stats.termSentAt[timedOut.pid], "timed-out one-shot never received SIGTERM")
            assert(termAt - started >= (timeoutMs - TIMER_TOLERANCE_MS) / 1000, "one-shot timer fired prematurely")
            assert(timeoutError.signal == SIGTERM and stats.reaped == before + 2, "SIGTERM must settle the timed-out child")
            local followup = newClient(wrapper, "fake-cli.py")
            local result, followupError = settle(scope, function(done) return followup:exec("follow-up", {}, done) end)
            assert(not followupError and result.text == "hello λ 🌱" and stats.reaped == before + 3, message(followupError))
            print("One-shot lifecycle: interrupt, deadline, reap and reuse")
        end)

        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            local client = newClient(wrapper, "fake-resident.py")
            local app, failure = settle(scope, function(done) return client:app_server({}, done) end)
            assert(app and not failure, message(failure))
            local pid = app.pid
            assert(pid == app.info.pid and app:is_alive())
            local observed = {}
            app:subscribe(function(event)
                local params = event.data.params
                if event.type == "item/completed" then
                    observed[params.turnId] = {text = params.item.text}
                elseif event.type == "turn/completed" then
                    observed[params.turn.id].done = params.turn.status == "completed"
                end
            end)
            local thread, threadError = settle(scope, function(done)
                return app:request("thread/start", {cwd = work, ephemeral = true}, done)
            end)
            assert(not threadError and thread.thread.id == "resident-thread", message(threadError))
            for _, turn in ipairs({{"remember fixture-λ", "remembered"}, {"recall", "fixture-λ"}}) do
                local result, err = settle(scope, function(done)
                    return app:request("turn/start", {threadId = thread.thread.id,
                        input = {{type = "text", text = turn[1]}}}, done)
                end)
                assert(not err, message(err))
                local turnId = result.turn.id
                await(scope, function() return observed[turnId] and observed[turnId].done end)
                assert(observed[turnId].text == turn[2] and app.pid == pid and app:is_alive())
            end
            local before = stats.reaped
            local status, closeError = settle(scope, function(done) return app:close(done) end)
            assert(not closeError and status.exit_code == 0 and status.signal == 0, message(closeError))
            assert(stats.reaped == before + 1 and not app:is_alive())
            print("Resident app-server: two turns on one PID and graceful close")
        end)
    end)
    task.with_timeout(ctx, 5, function()
        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            local timeoutMs = 300
            -- This upstream scenario ignores SIGTERM and stays alive on stdin EOF.
            local client = newClient(wrapper, "fake-resident.py", {FAKE_RESIDENT_SCENARIO = "close_hang"}, {
                timeout_ms = timeoutMs,
            })
            local app, problem = settle(scope, function(done) return client:app_server({}, done) end)
            assert(app and not problem, message(problem))
            local closeDone, closeError, exit = false, nil, nil
            local before = stats.reaped
            app:on_close(function(err, status) closeDone, closeError, exit = true, err, status end)
            local started = ctx.task.now()
            local _, requestError = settle(scope, function(done) return app:request("hold_request", {}, done) end)
            await(scope, function() return closeDone end)
            assert(requestError and requestError.kind == "timeout", message(requestError))
            assert(requestError.operation == "request" and requestError.method == "hold_request")
            assert(requestError.timeout_ms == timeoutMs and closeError and closeError.kind == "timeout")
            local termAt = assert(stats.termSentAt[app.pid], "timed-out resident never received SIGTERM")
            assert(termAt - started >= (timeoutMs - TIMER_TOLERANCE_MS) / 1000, "resident request timer fired prematurely")
            assert(exit.exit_code == 0 and exit.signal == SIGKILL and stats.reaped == before + 1, json.encode(exit))
            assert(not app:is_alive())
            print("Resident request deadline: connection closed and child reaped")
        end)
    end)
    task.with_timeout(ctx, 5, function()
        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            residentAgent.exercise(
                scope, newClient(wrapper, "interrupt-peer.py"), newClient(wrapper, "fake-cli.py"), work
            )
            print("Agent journal: interrupt acknowledged before settlement, stale ID harmless, follow-up succeeded")
        end)
    end)
    assert(stats.spawned == stats.reaped and stats.reaped == 10, "not every synthetic child was reaped")
    return "codex wrapper fixture passed (10 children reaped)"
end

return {exercise = exercise}
