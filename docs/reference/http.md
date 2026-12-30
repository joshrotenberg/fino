<!-- Generated from crates/fino/reference/http.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# http

Make HTTP requests, serve HTTP on the local machine and use WebSockets.

```luau
local http = require("@fino/http")
```

- [`http.request`](#httprequest)
- [`http.listen`](#httplisten)
- [`http.websocket`](#httpwebsocket)
- [`http.listen_websocket`](#httplisten_websocket)
- Types: [`RequestOptions`](#type-requestoptions), [`Response`](#type-response), [`Header`](#type-header), [`Server`](#type-server), [`Exchange`](#type-exchange), [`Writer`](#type-writer), [`WebSocket`](#type-websocket), [`WebSocketMessage`](#type-websocketmessage), [`WebSocketListener`](#type-websocketlistener)

## http.request

```luau
http.request(
    ctx: Context,
    scope: task.Scope,
    url: string,
    options: RequestOptions?,
): Response
```

Not described yet.

## http.listen

```luau
http.listen(ctx: Context, scope: task.Scope, port: number?): Server
```

Not described yet.

## http.websocket

```luau
http.websocket(ctx: Context, scope: task.Scope, url: string): WebSocket
```

Not described yet.

## http.listen_websocket

```luau
http.listen_websocket(ctx: Context, scope: task.Scope, port: number?): WebSocketListener
```

Not described yet.

## Types

### type RequestOptions

Not described yet.

Type name in a script: `http.RequestOptions`.

- `method: string?`
- `headers: {Header}?`
- `body: string?`
- `max_redirects: number?`

### type Response

Not described yet.

Type name in a script: `http.Response`.

- `status: number`
- `headers: {Header}`
- `Response.read(size: number?): string?`
- `Response.close(): ()`

### type Header

Not described yet.

Type name in a script: `http.Header`.

- `name: string`
- `value: string`

### type Server

Not described yet.

Type name in a script: `http.Server`.

- `url: string`
- `Server.accept(): Exchange`
- `Server.close(): ()`

### type Exchange

Not described yet.

Type name in a script: `http.Exchange`.

- `method: string`
- `target: string`
- `headers: {Header}`
- `body: string`
- `Exchange.respond(status: number, headers: {Header}?): Writer`

### type Writer

Not described yet.

Type name in a script: `http.Writer`.

- `Writer.write(data: string): boolean`
- `Writer.close(): ()`

### type WebSocket

Not described yet.

Type name in a script: `http.WebSocket`.

- `WebSocket.send(data: string, binary: boolean?): ()`
- `WebSocket.receive(): WebSocketMessage?`
- `WebSocket.close(): ()`

### type WebSocketMessage

Not described yet.

Type name in a script: `http.WebSocketMessage`.

- `type: "text" | "binary"`
- `data: string`

### type WebSocketListener

Not described yet.

Type name in a script: `http.WebSocketListener`.

- `url: string`
- `WebSocketListener.accept(): WebSocket`
- `WebSocketListener.close(): ()`

## Short type names

The signatures on this page write these types out in full.

- `http.Headers` = `{Header}`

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

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.http.request`, `ctx.http.listen`, `ctx.http.websocket`, `ctx.http.listen_websocket`
