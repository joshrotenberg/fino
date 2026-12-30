Read a stream of server-sent events over HTTP.

Server-sent events are text that a server keeps sending in one long response. This module is the client. To send events, use `http.listen` and write the text yourself, as the examples do.

## open

Sends a request and returns the stream when the response headers have arrived. It adds `Accept: text/event-stream` unless you set an `Accept` header. `options` are those of `http.request`, so you can send a `POST` with a body.

Raises when the status is not 200, when the `Content-Type` is not `text/event-stream`, when the body is compressed, and for every error of `http.request`. Status 204 gives a stream that is already at its end.

The stream belongs to `scope` and closes when the scope ends. There is no time limit. Put `task.with_timeout` around `task.scope` to set one for the whole stream.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local sse = require("@fino/sse")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            local writer = server.accept().respond(200, {{name = "Content-Type", value = "text/event-stream"}})
            writer.write("event: progress\ndata: 50\n\n")
            writer.write("event: progress\ndata: 100\n\n")
            writer.write("data: all\ndata: done\n\n")
            writer.close()
        end)

        local stream = sse.open(ctx, scope, server.url .. "/build")
        for event in stream.next do
            print(event.event, event.data)
        end
    end)
end)
```

```text
progress	50
progress	100
message	all
done
```

The module does not reconnect when a stream ends. To continue where it stopped, open a new stream and send the last ID in a `Last-Event-ID` header. A server that supports this skips the events that you already have.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local sse = require("@fino/sse")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function serve(server: http.Server)
    while true do
        local exchange = server.accept()
        local last = 0
        for _, header in exchange.headers do
            if header.name == "last-event-id" then
                last = tonumber(header.value) or 0
            end
        end
        -- Send one event, then end the response.
        local writer = exchange.respond(200, {{name = "Content-Type", value = "text/event-stream"}})
        writer.write(string.format("retry: 10\nid: %d\ndata: event %d\n\n", last + 1, last + 1))
        writer.close()
    end
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            serve(server)
        end)

        local headers: http.Headers = {}
        for _ = 1, 3 do
            local stream = sse.open(ctx, scope, server.url, {headers = headers})
            for event in stream.next do
                print(event.id, event.data)
            end
            headers = {{name = "Last-Event-ID", value = stream.last_event_id()}}
            scope.wait((stream.retry_ms() or 3000) / 1000)
        end
        scope.cancel()
    end)
end)
```

```text
1	event 1
2	event 2
3	event 3
```

## type Stream

An open event stream, from `sse.open`.

- `next`: waits for the next event, or returns `nil` when the stream has ended or was closed. An event that the server did not finish with an empty line is dropped. Raises when the connection breaks, when a line or the data of one event is larger than 1 MiB, and when another task is already waiting in `next`. An error from the connection or a limit closes the stream.
- `close`: closes the connection and drops events that you have not read. You can call it more than once.
- `last_event_id`: returns the last ID that the server sent, or an empty string. It works after the stream has ended.
- `retry_ms`: returns how many milliseconds the server asks you to wait before you reconnect, or `nil` when it did not say. It works after the stream has ended.

## type Event

One event from `Stream.next`.

- `event`: the name of the event. Default `"message"`.
- `data`: the text of the event. Several `data` lines are joined with `\n`. Bytes that are not UTF-8 are replaced.
- `id`: the last ID that the server sent, in this event or an earlier one, or an empty string.
