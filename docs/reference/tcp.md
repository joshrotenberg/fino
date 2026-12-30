<!-- Generated from crates/fino/reference/tcp.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# tcp

Open TCP connections, with or without TLS, and listen on the local machine.

```luau
local tcp = require("@fino/tcp")
```

- [`tcp.connect`](#tcpconnect)
- [`tcp.listen`](#tcplisten)
- Types: [`ConnectOptions`](#type-connectoptions), [`Stream`](#type-stream), [`Address`](#type-address), [`Listener`](#type-listener)

## tcp.connect

```luau
tcp.connect(
    ctx: Context,
    scope: task.Scope,
    host: string,
    port: number,
    options: ConnectOptions?,
): Stream
```

Not described yet.

## tcp.listen

```luau
tcp.listen(ctx: Context, scope: task.Scope, port: number?): Listener
```

Not described yet.

## Types

### type ConnectOptions

Not described yet.

Type name in a script: `tcp.ConnectOptions`.

- `read tls: boolean?`
- `read ttl: number?`

### type Stream

Not described yet.

Type name in a script: `tcp.Stream`.

- `read local_address: Address`
- `read remote_address: Address`
- `read Stream.read(size: number?): string?`
- `read Stream.write(data: string): ()`
- `read Stream.shutdown_write(): ()`
- `read Stream.close(): ()`

### type Address

Not described yet.

Type name in a script: `tcp.Address`.

- `read ip: string`
- `read port: number`

### type Listener

Not described yet.

Type name in a script: `tcp.Listener`.

- `read address: Address`
- `read Listener.accept(): Stream`
- `read Listener.close(): ()`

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

- `Context`: `ctx.tcp.connect`, `ctx.tcp.listen`
