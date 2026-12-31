--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local sse = require("@fino/sse")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local url = assert(args[1])

assert(task.with_timeout(ctx, 5, function()
    return task.scope(ctx, function(scope)
        local stream = sse.open(ctx, scope, url .. "/events")
        local first: sse.Event = assert(stream.next())
        assert(first.event == "update" and first.data == "alpha\nλ\n�(�(" and first.id == "7")
        assert(stream.last_event_id() == "7" and stream.retry() == 0.125)

        local second = assert(stream.next())
        assert(second.event == "message" and second.data == "" and second.id == "7")
        assert(stream.retry() == 0.125)

        local third = assert(stream.next())
        assert(third.event == "message" and third.data == " space:colon" and third.id == "")
        assert(stream.retry() == 0.2)
        assert(stream.next() == nil)
        assert(stream.next() == nil, "EOF must remain settled")
        assert(stream.last_event_id() == "" and stream.retry() == 0.333)
    end)
end) == "completed")
print("SSE parsed split events, retained fields, and discarded the incomplete event")

local received = false
local ok, failure = pcall(function()
    task.with_timeout(ctx, 0.8, function()
        task.scope(ctx, function(scope)
            local stream = sse.open(ctx, scope, url .. "/deadline")
            assert(assert(stream.next()).data == "started")
            received = true
            stream.next()
            error("deadline read resumed")
        end)
    end)
end)
assert(received and not ok and string.find(tostring(failure), "evaluation deadline exceeded", 1, true))
print("SSE deadline closed the live response")

assert(task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local stream = sse.open(ctx, scope, url .. "/cancel")
        assert(assert(stream.next()).data == "started")
        scope.defer(function()
            assert(scope.cancel())
        end)
        stream.next()
        error("cancelled read resumed")
    end)
end) == "cancelled")
print("SSE scope cancellation closed the live response")

assert(task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local listener = http.listen(ctx, scope)
        local resume = false
        scope.spawn(function()
            local writer = listener.accept().respond(200, {{name = "content-type", value = "text/event-stream"}})
            assert(writer.write("retry: 41\nevent: resumed\n"))
            while not resume do
                scope.wait(0.005)
            end
            assert(writer.write("data: continued\n\n"))
            writer.close()
        end)

        local stream = sse.open(ctx, scope, listener.url)
        local reader = scope.spawn(function()
            stream.next()
            error("cancelled reader resumed")
        end)
        while stream.retry() ~= 0.041 do
            scope.wait(0.005)
        end
        assert(reader.cancel())
        resume = true
        local event = assert(stream.next())
        assert(event.event == "resumed" and event.data == "continued")
        assert(stream.next() == nil)
    end)
end) == "completed")
print("SSE resumed after cancelling only the reader")

assert(task.with_timeout(ctx, 5, function()
    return task.scope(ctx, function(scope)
        for _, invalid in {
            {path = "/bad-type", message = "Content-Type of text/event-stream"},
            {path = "/bad-encoding", message = "identity Content-Encoding"},
            {path = "/bad-status", message = "SSE request returned HTTP 503"},
        } do
            local opened, problem = pcall(sse.open, ctx, scope, url .. invalid.path, nil)
            assert(not opened and string.find(tostring(problem), invalid.message, 1, true))
        end
        local stopped = sse.open(ctx, scope, url .. "/stop")
        assert(stopped.next() == nil)
        stopped.close()

        local oversized = sse.open(ctx, scope, url .. "/oversize")
        local bounded, problem = pcall(oversized.next)
        assert(not bounded and string.find(tostring(problem), "event-stream line exceeds 1 MiB", 1, true))
        assert(oversized.next() == nil)

        local stream = sse.open(ctx, scope, url .. "/followup", {
            headers = {
                {name = "Accept", value = "text/event-stream, application/json"},
                {name = "Last-Event-ID", value = "7"},
            },
        })
        local final = assert(stream.next())
        assert(final.data == "next" and final.id == "8")
        local renamed, hint = pcall((stream :: any).retry_ms)
        assert(not renamed and string.find(tostring(hint), "retry_ms was replaced by retry, in seconds", 1, true))
        scope.defer(function()
            local concurrentlyRead, overlap = pcall(stream.next)
            assert(not concurrentlyRead and string.find(tostring(overlap), "already has a pending read", 1, true))
            stream.close()
        end)
        assert(stream.next() == nil)
        stream.close()
        stream.close()
        assert(stream.next() == nil and stream.last_event_id() == "8")
    end)
end) == "completed")
print("SSE rejected invalid responses and opened a follow-up in the same VM")
