<!-- Generated from crates/fino/reference/sse.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# sse

Read a stream of server-sent events over HTTP.

```luau
local sse = require("@fino/sse")
```

- [`sse.open`](#sseopen)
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

Not described yet.

## Types

### type Stream

Not described yet.

Type name in a script: `sse.Stream`.

- `read Stream.next(): Event?`
- `read Stream.close(): ()`
- `read Stream.last_event_id(): string`
- `read Stream.retry_ms(): number?`

### type Event

Not described yet.

Type name in a script: `sse.Event`.

- `read event: string`
- `read data: string`
- `read id: string`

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
