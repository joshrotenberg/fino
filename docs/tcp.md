# Scoped TCP streams

`@fino/tcp` provides outbound TCP streams with optional TLS and plain loopback listeners. The CLI supplies the provider at `ctx.tcp`, with outbound access to both local and remote destinations. Rust embedders grant it with `fino::install_tcp(&lua, &ctx)`. The HTTP grant is independent.

<!-- sample: wrap=scope -->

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

- `tcp.connect(ctx, scope, host, port, options?)` connects to an IPv4 address, IPv6 address, or DNS hostname. Use ASCII hostnames and encode international labels as Punycode. IPv6 literals with a zone ID such as `%en0` are unsupported. The options are `tls` and `ttl`, and any other key raises an error before a connection opens. The exact name `localhost` (case-insensitive) connects directly to IPv4 loopback. `tcp.listen(ctx, scope, port?)` binds IPv4 loopback. Omit the port or pass zero to allocate one. The listener's `address` and a stream's `local_address` and `remote_address` contain `ip` and `port`.
- `read(size?)` yields for available bytes and returns up to the requested size. Read sizes run from 1 byte to 16 KiB, with a 16 KiB default. A `nil` result means read EOF or explicit stream close. Peer EOF leaves the write side available.
- `write(data)` sends a Luau byte string in bounded chunks and yields under backpressure. Each stream supports one pending read and one pending write at the same time. Cancelling a writer leaves its already-sent bytes on the connection.
- `shutdown_write()` sends TCP EOF and leaves the read side open. Call it after pending writes finish. `close()` releases a stream or stops a listener. Accepted streams belong to the listener's task scope and can finish after the listener stops accepting. Scope cancellation or a deadline releases all of its streams and listeners.
- On Unix a task that waits in `read`, `write`, `accept`, or `connect` sleeps until the socket is ready or the dial settles, and uses no CPU meanwhile. [How tasks wait](task-scheduler.md#waiting-without-polling)
- The provider grants up to 32 open connections, pending dials, and listeners per context. At capacity, `accept()` waits for a slot. Closing a socket frees its slot for another operation. Native failures reach Rust as `fino::TcpError` with a `kind`.

The task deadline covers waiting for a resolver slot, system lookup, and all connection attempts. Fino tries addresses in resolver order and reports the successful peer in `remote_address`. TCP, HTTP, and WebSocket share a process-wide cap of eight system lookups. A lookup that outlives the task can hold its slot until the OS returns. Fino discards a late result without connecting. Failed and empty lookups raise `TcpError` with kind `dns`. If no resolved address accepts the connection, the kind is `connect`. [Resolver and scope tests](../crates/fino/src/network/tcp_tests.rs)

## Socket TTL

Pass `{ttl = 37}` to set the outgoing packet TTL on IPv4 or the unicast hop limit on IPv6. Fino accepts an integer from 1 through 255. Omitting `ttl` keeps the OS default. Fino applies the setting to the connected socket before handing it to the script or starting a TLS handshake. With this option, IPv4-mapped destinations use an IPv4 socket. TLS still verifies the identity supplied to `connect`. Malformed values raise `TcpError` of kind `invalid` before dialing. OS socket-option failures raise `socket_option`. [Socket tests](../crates/fino/src/tcp/tests.rs)

[Runnable plain TCP echo](../crates/fino/examples/tcp-loopback.luau) · [CLI and embedding tests](../crates/fino/tests/tcp_loopback.rs)

## Verified TLS

Pass `{tls = true}` in the final argument to negotiate TLS 1.2 or 1.3 before returning a stream. Fino verifies the certificate against the requested DNS name or numeric IP address and a bundled set of WebPKI roots. The CLI's `FINO_TCP_CA_FILE` and Rust's `fino::install_tcp_with_ca(&lua, &ctx, pem_bytes)` replace the TCP roots with a PEM bundle. The bundle must contain at least one valid certificate. HTTP and WebSocket use their own trust configuration.

<!-- before
local tcp = require("@fino/tcp")
local port = 443
-->
<!-- sample: wrap=scope check -->

```luau
local stream = tcp.connect(ctx, scope, "localhost", port, {tls = true})
stream.write("hello\0\255")
stream.shutdown_write()
local reply = stream.read()
```

The task deadline covers DNS, dialing, and the handshake. Handshake and verification failures raise `TcpError` of kind `tls`. Invalid CA bundles raise `tls_config`. With TLS, `write()` flushes its encrypted bytes to the socket before returning. If a writer is cancelled, a later operation can flush any chunk that TLS already accepted. `shutdown_write()` sends TLS `close_notify` before half-closing the socket. It leaves the read side open for the peer's reply. An EOF without `close_notify` raises a read error after any buffered plaintext and releases the socket. Reads keep raising that error until `close()`. Use `close()` or end the scope to release an open connection immediately.

[Strict Luau binary echo](../crates/fino/examples/tcp-tls.luau) · [Certificate, handshake deadline, and pinned runtime tests](../crates/fino/tests/tcp_tls.rs)
