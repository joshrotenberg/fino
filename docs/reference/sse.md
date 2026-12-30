<!-- Generated from crates/fino/reference/sse.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# sse

Read a stream of server-sent events over HTTP.

```luau
local sse = require("@fino/sse")
```

Server-sent events are text that a server keeps sending in one long response. This module is the client. To send events, use `http.listen` and write the text yourself, as the examples do.

- [`sse.open`](#sseopen): Sends a request and returns the stream when the response headers have arrived.
- Types: [`Stream`](#type-stream), [`Event`](#type-event)

## sse.open

```luau
sse.open(
    ctx: http.Context,
    scope: task.Scope,
    url: string,
    options: http.RequestOptions?,
): Stream
```

Sends a request and returns the stream when the response headers have arrived. It adds `Accept: text/event-stream` unless you set an `Accept` header. `options` are those of `http.request`, so you can send a `POST` with a body.

Raises when the status is not 200, when the `Content-Type` is not `text/event-stream`, when the body is compressed, and for every error of `http.request`. Status 204 gives a stream that is already at its end.

The stream belongs to `scope` and closes when the scope ends. There is no time limit. Put `task.with_timeout` around `task.scope` to set one for the whole stream.

Example:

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

Output:

```text
progress	50
progress	100
message	all
done
```

The module does not reconnect when a stream ends. To continue where it stopped, open a new stream and send the last ID in a `Last-Event-ID` header. A server that supports this skips the events that you already have.

Example:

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

Output:

```text
1	event 1
2	event 2
3	event 3
```

## Types

### type Stream

An open event stream, from `sse.open`.

Type name in a script: `sse.Stream`.

- `read Stream.next(): Event?`: waits for the next event, or returns `nil` when the stream has ended or was closed. An event that the server did not finish with an empty line is dropped. Raises when the connection breaks, when a line or the data of one event is larger than 1 MiB, and when another task is already waiting in `next`. An error from the connection or a limit closes the stream.
- `read Stream.close(): ()`: closes the connection and drops events that you have not read. You can call it more than once.
- `read Stream.last_event_id(): string`: returns the last ID that the server sent, or an empty string. It works after the stream has ended.
- `read Stream.retry_ms(): number?`: returns how many milliseconds the server asks you to wait before you reconnect, or `nil` when it did not say. It works after the stream has ended.

### type Event

One event from `Stream.next`.

Type name in a script: `sse.Event`.

- `read event: string`: the name of the event. Default `"message"`.
- `read data: string`: the text of the event. Several `data` lines are joined with `\n`. Bytes that are not UTF-8 are replaced.
- `read id: string`: the last ID that the server sent, in this event or an earlier one, or an empty string.

## Types from other modules

`task.Scope` is described on the [task](task.md) page.

```luau
type Scope = {
    read spawn: (() -> ()) -> task.Handle,
    read defer: (() -> ()) -> task.Handle,
    read delay: (seconds: number, () -> ()) -> task.Handle,
    read wait: (seconds: number?) -> number,
    read cancel: () -> boolean,
    read resource_owner: () -> unknown,
}
```

`http.RequestOptions` is described on the [http](http.md) page.

```luau
type RequestOptions = {
    method: string?,
    headers: {http.Header}?,
    body: string?,
    max_redirects: number?,
}
```

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `http.Context`: `ctx.http.request`, `ctx.http.listen`, `ctx.http.websocket`, `ctx.http.listen_websocket`
