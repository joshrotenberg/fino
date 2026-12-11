# Scoped TCP streams

`@fino/tcp` provides plain TCP streams and listeners. The CLI supplies the provider at `ctx.tcp`, with outbound access to both local and remote destinations. Rust embedders grant it with `fino::install_tcp(&lua, &ctx)`. The HTTP grant is independent.

```luau
local tcp = require("@fino/tcp")
local listener = tcp.listen(ctx, scope)
scope.spawn(function()
    local peer = listener.accept()
    local parts = {}
    local data = peer.read()
    while data ~= nil do
        table.insert(parts, data)
        data = peer.read()
    end
    peer.write(table.concat(parts))
    peer.shutdown_write()
end)

local stream = tcp.connect(ctx, scope, listener.address.ip, listener.address.port)
stream.write("hello\0\255")
stream.shutdown_write()
local reply = stream.read()
while reply ~= nil do
    print(reply)
    reply = stream.read()
end
```

- `tcp.connect(ctx, scope, host, port)` connects to an IPv4 address, IPv6 address, or DNS hostname. Use ASCII hostnames and encode international labels as Punycode. IPv6 literals with a zone ID such as `%en0` are unsupported. The exact name `localhost` (case-insensitive) connects directly to IPv4 loopback. `tcp.listen(ctx, scope, port?)` binds IPv4 loopback. Omit the port or pass zero to allocate one. The listener's `address` and a stream's `local_address` and `remote_address` contain `ip` and `port`.
- `read(size?)` yields for available bytes and returns up to the requested size. Read sizes run from 1 byte to 16 KiB, with a 16 KiB default. A `nil` result means read EOF or explicit stream close. Peer EOF leaves the write side available.
- `write(data)` sends a Luau byte string in bounded chunks and yields under backpressure. Each stream supports one pending read and one pending write at the same time. Cancelling a writer leaves its already-sent bytes on the connection.
- `shutdown_write()` sends TCP EOF and leaves the read side open. Call it after pending writes finish. `close()` releases a stream or stops a listener. Accepted streams belong to the listener's task scope and can finish after the listener stops accepting. Scope cancellation or a deadline releases all of its streams and listeners.
- The provider grants up to 32 open connections, pending dials, and listeners per context. At capacity, `accept()` waits for a slot. Closing a socket frees its slot for another operation. Native failures reach Rust as `fino::TcpError` with a `kind`.

The task deadline covers waiting for a resolver slot, system lookup, and all connection attempts. Fino tries addresses in resolver order and reports the successful peer in `remote_address`. TCP, HTTP, and WebSocket share a process-wide cap of eight system lookups. A lookup that outlives the task can hold its slot until the OS returns. Fino discards a late result without connecting. Failed and empty lookups raise `TcpError` with kind `dns`. If no resolved address accepts the connection, the kind is `connect`. [Resolver and scope tests](../crates/fino/src/network/tcp_tests.rs)

[Runnable binary echo](../crates/fino/examples/tcp-loopback.luau) · [CLI and embedding tests](../crates/fino/tests/tcp_loopback.rs)
