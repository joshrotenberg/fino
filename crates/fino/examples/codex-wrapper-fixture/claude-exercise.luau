--!nonstrict
local compat = require("./compat")
local wrapperPackage = require("./package")
local support = require("./support")
local host = require("@fino/host")
local json = require("@fino/json")
local task = require("@fino/task")

local await, settle, message = support.await, support.settle, support.message

local function exercise(ctx: host.Context, args: host.Args): string
    local python, work = args[1], args[2]
    assert(python and work, "expected the Python executable and staged fixture directory")
    local stats = {spawned = 0, reaped = 0, writable_retries = 0, termSentAt = {}}

    local function open(scope)
        local load = wrapperPackage.load(compat.bind(ctx, scope, python, work, "claude_wrapper", stats))
        return load("claude_wrapper")
    end

    local function newClient(wrapper, peer, env, options)
        return support.client(wrapper, "claude", work, peer, env, options)
    end

    local function duplex(scope, client)
        local session, err = settle(scope, function(done)
            return client:duplex({}, done)
        end)
        assert(session and not err and session:is_alive(), message(err))
        return session
    end

    local function close(scope, session)
        local before = stats.reaped
        local status, err = settle(scope, function(done)
            return session:close(done)
        end)
        assert(not err and status.exit_code == 0 and status.signal == 0, message(err))
        assert(not session:is_alive() and stats.reaped == before + 1)
    end

    task.with_timeout(ctx, 15, function()
        task.scope(ctx, function(scope)
            local client = newClient(open(scope), "fake-cli.py", {FAKE_STREAM_STDERR = "1"})
            local kinds, deltas, stderr = {}, {}, ""
            local complete, result, failure = false, nil, nil
            local op = client:stream("probe input", {}, {
                on_event = function(event)
                    assert(not complete, "stream event arrived after completion")
                    table.insert(kinds, event.type)
                    if event.type == "stream_event" then
                        table.insert(deltas, event.data.event.delta.text)
                    end
                end,
                on_stderr = function(chunk) stderr ..= chunk end,
                on_done = function(err, value)
                    complete, result, failure = true, value, err
                end,
            })
            assert(not op.done)
            await(scope, function() return complete end)
            assert(not failure, message(failure))
            assert(op.done and #deltas == 1 and deltas[1] == "hello")
            assert(kinds[1] == "system" and kinds[#kinds] == "result")
            assert(result.text == "hello λ 🌱" and result.session_id == "session-test")
            assert(result.native.unknown_null == json.null and stderr == "synthetic stream stderr\n")
            assert(stats.reaped == 1)
            print("Claude stream: native text delta, Unicode, stderr and JSON null")
        end)

        task.scope(ctx, function(scope)
            local client = newClient(open(scope), "fake-cli.py", {FAKE_SCENARIO = "capture"})
            local session = assert(client:session({history_limit = 2}))
            local first, err = settle(scope, function(done)
                return session:send("first marker", {}, done)
            end)
            assert(not err and first.session_id == "session-test", message(err))
            local prompt = string.rep("probe-λ-", 32768)
            local retries = stats.writable_retries
            local second, failure = settle(scope, function(done)
                return session:send(prompt, {}, done)
            end)
            assert(not failure, message(failure))
            local observed = json.decode(second.text)
            local resume
            for index, flag in ipairs(observed.argv) do
                if flag == "--resume" then
                    resume = observed.argv[index + 1]
                end
            end
            assert(observed.prompt == prompt and resume == session:id() and resume == first.session_id)
            assert(session:turn_count() == 2 and #session:history() == 2 and not session:busy())
            assert(stats.writable_retries > retries, "the fixture did not exercise backpressure")
            print("Claude resume: same native ID and exact stdin bytes under backpressure")
        end)

        task.scope(ctx, function(scope)
            local wrapper = open(scope)
            local hang = {FAKE_SESSION_HANG = "1"}
            local client = newClient(wrapper, "fake-cli.py", hang)
            local live, complete, failure = false, false, nil
            local before = stats.reaped
            local op = client:stream("cancel", {}, {
                on_event = function(event)
                    if event.type == "stream_event" then live = true end
                end,
                on_done = function(err) complete, failure = true, err end,
            })
            await(scope, function() return live end)
            assert(not op.done and op:cancel())
            await(scope, function() return complete end)
            assert(op.done and failure and failure.kind == "cancelled" and failure.signal == 15, message(failure))
            assert(stats.reaped == before + 1)

            local timeoutMs = 200
            local slow = newClient(wrapper, "fake-cli.py", hang, {timeout_ms = timeoutMs})
            local started = ctx.task.now()
            local _, err, timedOut = settle(scope, function(done)
                return slow:query("deadline", {}, done)
            end)
            assert(err and err.kind == "timeout" and err.signal == 15, message(err))
            local termAt = assert(stats.termSentAt[timedOut.pid], "timed-out child never received SIGTERM")
            local elapsedMs = (termAt - started) * 1000
            assert(elapsedMs >= timeoutMs - 25, "Claude timer fired prematurely")
            -- Allow a delayed scheduler tick while still catching the three-second fallback.
            assert(elapsedMs <= timeoutMs + 1000, ("Claude timer fired too late (%.0f ms)"):format(elapsedMs))
            assert(stats.reaped == before + 2)
            print("Claude one-shot lifecycle: live cancellation, deadline and child reaping")
        end)

        task.scope(ctx, function(scope)
            local session = duplex(scope, newClient(open(scope), "fake-resident.py"))
            local pid = session.pid
            local initIds, deltas = {}, {}
            session:subscribe(function(event)
                if event.type == "system" and event.data.subtype == "init" then
                    assert(event.data.pid == pid, "resident turn changed process")
                    table.insert(initIds, event.data.session_id)
                elseif event.type == "stream_event" then
                    table.insert(deltas, event.data.event.delta.text)
                end
            end)
            for _, turn in ipairs({{"remember fixture-λ", "remembered"}, {"recall", "fixture-λ"}}) do
                local result, err = settle(scope, function(done)
                    return session:send(turn[1], done)
                end)
                assert(not err and result.text == turn[2] and result.session_id == "resident-claude", message(err))
                assert(session:is_alive() and session.pid == pid and session:id() == result.session_id)
            end
            assert(#initIds == 2 and initIds[1] == initIds[2] and initIds[1] == "resident-claude")
            assert(#deltas == 2 and deltas[1] == "remembered" and deltas[2] == "fixture-λ")
            close(scope, session)
            print("Claude duplex: two streamed turns on one native session and PID")
        end)

        task.scope(ctx, function(scope)
            local session = duplex(scope, newClient(open(scope), "interrupt-peer.py"))
            local pid = session.pid
            local live, settled, interruption = false, false, nil
            session:subscribe(function(event)
                if event.type == "stream_event" and event.data.event.delta.text == "working" then
                    live = true
                end
            end)
            local first = session:send("interrupt this turn", function(err)
                settled, interruption = true, err
            end)
            await(scope, function() return live end)
            local ack, ackError = settle(scope, function(done)
                return session:interrupt(done)
            end)
            assert(not ackError and ack.pid == pid and not settled and not first.done, message(ackError))
            local _, busy = settle(scope, function(done)
                return session:send("too early", done)
            end)
            assert(busy and busy.kind == "busy" and not settled, message(busy))
            local _, settleError = settle(scope, function(done)
                return session:request("fixture/settle", {}, done)
            end)
            assert(not settleError, message(settleError))
            await(scope, function() return settled end)
            assert(first.done and interruption and interruption.kind == "provider")
            assert(interruption.message == "synthetic interrupted result")
            local nextTurn, nextError = settle(scope, function(done)
                return session:send("follow-up after settlement", done)
            end)
            assert(not nextError and nextTurn.text == "follow-up finished", message(nextError))
            assert(nextTurn.session_id == "claude-interrupt-fixture" and session:id() == nextTurn.session_id)
            assert(session:is_alive() and session.pid == pid)
            close(scope, session)
            print("Claude duplex interrupt: acknowledgement, busy until terminal result, same-PID follow-up")
        end)
    end)

    assert(stats.spawned == 7 and stats.reaped == 7, "not every Claude peer child was reaped")
    return "claude wrapper fixture passed (7 children reaped)"
end

return {exercise = exercise}
