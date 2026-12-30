# HTTP with task scopes

`@fino/http` provides a typed HTTP/1.1 client for HTTP and HTTPS and a plain HTTP loopback listener. Both use the task scope for cleanup. The CLI supplies the provider at `ctx.http`. Rust embedders grant that capability explicitly with `fino::install_http(&lua, &ctx)`.

<!-- sample: wrap=ctx -->

```luau
local http = require("@fino/http")
local task = require("@fino/task")

task.with_timeout(ctx, 2, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            local exchange = server.accept()
            local writer = exchange.respond(200, {{name = "content-type", value = "text/plain"}})
            assert(writer.write("hello"))
            writer.close()
        end)
        local response = http.request(ctx, scope, server.url .. "/")
        local chunk = response.read()
        while chunk ~= nil do
            print(chunk)
            chunk = response.read()
        end
    end)
end)
```

- `http.request(ctx, scope, url, options?)` waits for response headers and returns `status`, `headers`, `read(size?)`, and `close()`. A read yields until bytes arrive and returns `nil` at EOF. Read sizes range from 1 byte to 16 KiB. EOF and explicit close both release the connection.
- Request options are `method` (default `GET`), `headers`, `body`, and `max_redirects`. Headers are an array of `{name, value}` pairs, with duplicates represented as separate entries. Request and response bodies are byte strings. Requests have a 1 MiB body limit, and the provider supplies Host, connection, and framing headers.
- `http.listen(ctx, scope, port?)` binds `127.0.0.1`. Omit the port or pass zero to allocate one. The server exposes its `url`, `accept()`, and `close()`. Each accepted exchange exposes `method`, `target` (path and query for a normal request), `headers`, and the buffered request `body`. Call `respond(status, headers?)` to start the streamed response. The writer's `write(data)` reports whether it queued all the bytes, and `close()` marks the end of the body. Each listener reads up to eight connections concurrently, with ten-second limits on receiving request headers and bodies.
- The client accepts `http://` and `https://` URLs with ASCII hostnames, IPv4 literals, or bracketed IPv6 literals. Use Punycode for internationalized hostname labels. Default ports are 80 and 443 respectively. Each request opens its own connection.
- Use `task.with_timeout` around a scope for a deadline. Call `scope.cancel()` to cancel its operations. Either path closes owned sockets before returning. Respond to accepted exchanges and close their writers to finish them within a running server scope. The provider allows up to 32 active requests and listeners per context. Provider errors reach Rust as `fino::HttpError` with a `kind`, and HTTP statuses such as `404` appear in the response. [Operation deadlines](task-scheduler.md#operation-deadlines)

The example waits for the client to acknowledge the first response bytes before sending the rest. The tests also use an independent loopback peer to observe disconnection after a deadline and explicit cancellation, then answer a follow-up request on the same peer. [Runnable Luau fixture](../crates/fino/examples/http-loopback.luau) · [CLI and embedding tests](../crates/fino/tests/http_loopback.rs)

## Hostname resolution

The client uses the system resolver for hostnames and tries the returned addresses in order. Numeric addresses and the exact name `localhost` (case-insensitive) bypass lookup. The latter connects to IPv4 loopback. The client sends the URL authority in the Host header and uses the URL hostname for TLS identity. A redirect chain reuses the address that accepted the first connection.

The task deadline covers waiting for a lookup slot, resolution, and connection setup. If cancellation or a deadline ends the scope during a system lookup, Fino drops the pending result and closes the HTTP worker. The system lookup may keep running until the OS returns. Fino shares a cap of eight active system lookups per process across [TCP](tcp.md), HTTP, and WebSocket, including lookups still settling after cancellation. Further lookups wait for a slot within their task deadlines. Lookup failures and empty results raise `dns`. A failure to connect to any resolved address raises `connect`. [Scope and resolver tests](../crates/fino/src/network/http_tests.rs)

## HTTPS trust

HTTPS uses TLS 1.2 or 1.3, offers HTTP/1.1 through ALPN, and verifies the certificate chain against a bundled set of WebPKI roots. It checks a DNS subject alternative name for a hostname and an IP subject alternative name for a numeric URL. The CLI's `FINO_HTTP_CA_FILE` environment variable replaces the bundled roots with a PEM certificate bundle. Rust hosts can pass the same bundle to `fino::install_http_with_ca(&lua, &ctx, pem_bytes)`. The caller selects these roots when granting the provider. Requests share the existing task scope and deadline through the handshake. TLS handshake and certificate failures reach Rust as `HttpError` with kind `tls`. Invalid CA bundles fail with kind `tls_config`.

A custom bundle must contain at least one certificate. A malformed certificate rejects the bundle during CLI context creation or host installation.

<!-- sample: skip="it needs a local HTTPS server and its certificate" -->

```sh
FINO_HTTP_CA_FILE=/path/to/ca.pem fino crates/fino/examples/https-client.luau https://localhost:8443/start
```

The test creates its own CA and uses a DNS certificate in the CLI and an IP certificate in an embedded host. Its loopback server redirects before streaming binary bytes. [Runnable Luau fixture](../crates/fino/examples/https-client.luau) · [HTTPS tests](../crates/fino/tests/http_loopback/tls.rs)

## Redirects

<!-- before
local http = require("@fino/http")
local server = http.listen(ctx, scope)
scope.spawn(function() server.accept().respond(204).close() end)
local url = server.url
-->
<!-- sample: wrap=scope -->

```luau
local response = http.request(ctx, scope, url, {max_redirects = 2})
```

`max_redirects` is an integer from 0 through 10 and defaults to 0, which returns the first response. Enabling redirects validates the initial URL as an RFC 3986 URI before connecting. On 301, 302, 303, 307, and 308, the standard provider follows a single `Location` at the same scheme, host, and effective port. Host spelling must match apart from ASCII case. Relative references are resolved against the current URL, and fragments are omitted from requests. Missing `Location` leaves the response available to the caller. Invalid targets, credentials in redirect URLs, cross-origin targets, multiple `Location` fields, and exhausted limits raise a typed `HttpError` with kind `redirect`. [HTTP redirect semantics](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.4)

301 and 302 convert POST to GET. 303 uses GET or keeps HEAD. Those conversions discard the request body and its content-specific headers. 307 and 308 preserve the method and body. Caller headers such as `Authorization` and `Cookie` are replayed on same-origin hops. Fino discards intermediate responses and closes their connections before starting the next hop. The same task scope and deadline cover the entire chain, and the final response still streams through `read`. [Redirect tests](../crates/fino/tests/http_loopback/redirects.rs)

## WebSockets

The same HTTP provider grants `http.websocket(ctx, scope, url)` and `http.listen_websocket(ctx, scope, port?)`. The client accepts `ws://` and `wss://` URLs with the same [hostname resolution](#hostname-resolution) as HTTP. Their default ports are 80 and 443. The secure client applies the [HTTPS trust settings](#https-trust), including `FINO_HTTP_CA_FILE` in the CLI and `install_http_with_ca` in a Rust host. It verifies the certificate against the URL hostname or IP before sending the upgrade request. The task deadline covers lookup, connection, TLS, and upgrade. Certificate and TLS negotiation failures raise a typed `tls` error. Upgrade failures, including redirect responses, raise `websocket_handshake`. [Opening handshake](https://www.rfc-editor.org/rfc/rfc6455.html#section-4.1)

The dedicated plain WebSocket listener binds `127.0.0.1`. Omit the port or pass zero to allocate one, then use its `url` and call `accept()` for a socket after its WebSocket handshake.

<!-- before
local http = require("@fino/http")
-->
<!-- sample: wrap=scope -->

```luau
local listener = http.listen_websocket(ctx, scope)
scope.spawn(function()
    local peer = listener.accept()
    local message = assert(peer.receive())
    peer.send(message.data, message.type == "binary")
    peer.close()
end)
local socket = http.websocket(ctx, scope, listener.url .. "/echo")
socket.send("echo\0\255", true)
assert(assert(socket.receive()).data == "echo\0\255")
assert(socket.receive() == nil)
```

- `send(data, binary?)` yields until the message is written. Text is UTF-8. Set `binary` to send arbitrary bytes. The maximum message size is 1 MiB.
- `receive()` yields for one complete message and returns `{type = "text" | "binary", data = string}` or `nil` after a clean close. An empty payload is a message.
- `close()` sends a normal close frame and gives the peer up to one second for the reply and transport shutdown. Fino uses the same limit when the peer closes first and raises `websocket` if the reply and shutdown time out. Orderly WSS shutdown sends a TLS close notification. Closing the listener releases its accepted sockets. Scope cancellation and deadlines close the transport immediately, even when a handshake or read is outstanding. The listener allows eight simultaneous connections and gives each inbound handshake ten seconds. [WebSocket closing handshake](https://www.rfc-editor.org/rfc/rfc6455.html#section-7.1.2)
- This dedicated loopback listener accepts native peers and responds with HTTP 403 when a handshake supplies an `Origin` header. [WebSocket origin handling](https://www.rfc-editor.org/rfc/rfc6455.html#section-10.2)

[Loopback fixture](../crates/fino/examples/websocket-loopback.luau) · [Outbound client example](../crates/fino/examples/websocket-client.luau) · [Host and CLI TLS tests](../crates/fino/tests/websocket_loopback/wss.rs)

## Server-Sent Events

`@fino/sse` reads one event stream through the same HTTP provider and task scope. `sse.open(ctx, scope, url, options?)` takes the standard HTTP request options, defaults to GET, and sets `Accept: text/event-stream` if the caller has supplied no Accept header. A successful stream needs status 200, a single `text/event-stream` Content-Type, and absent or identity Content-Encoding. Status 204 returns an empty stream. Invalid responses raise an error and release the response.

<!-- before
local server = require("@fino/http").listen(ctx, scope)
scope.spawn(function()
    local writer = server.accept().respond(200, {{name = "content-type", value = "text/event-stream"}})
    writer.write("event: tick\nid: 1\ndata: one\n\n")
    writer.close()
end)
local url = server.url
-->
<!-- sample: wrap=scope -->

```luau
local sse = require("@fino/sse")
local stream = sse.open(ctx, scope, url)
local event = stream.next()
while event ~= nil do
    print(event.event, event.id, event.data)
    event = stream.next()
end
```

- `next()` yields for one event or returns `nil` at EOF. A stream supports one pending read. Cancelling that reader task allows another task in the same scope to continue from the buffered data. Each event exposes `event` (default `"message"`), `data`, and the current `id`. The decoder handles split UTF-8, an initial BOM, LF, CRLF, and CR. It replaces malformed UTF-8, joins multiline data with newlines, and discards the unfinished event at EOF.
- `last_event_id()` exposes the ID committed by the last complete event block. `retry()` exposes the latest valid retry interval in seconds, or `nil` when the server sent none. The protocol sends whole milliseconds, up to `2^53 - 1`. `scope.wait(stream.retry() or 3)` waits before the next attempt. Callers can use these values to open another stream, including passing `Last-Event-ID` in the request headers.
- `close()` releases the HTTP response and discards buffered event data. The owning scope also releases the response on a deadline or cancellation. The decoder limits each raw line and the assembled data buffer to 1 MiB, including the newlines between data fields.

[Event-stream specification](https://html.spec.whatwg.org/multipage/server-sent-events.html#event-stream-interpretation) · [CLI and embedding fixture](../crates/fino/examples/sse-loopback.luau)

## Run a streaming checksum service

From the repository root, start the service in one terminal. The bundled TOML config selects `Cargo.lock`. To sample another file, set `file` to a path relative to the server's working directory or an absolute path. The service requests a [bounded binary read](filesystem-operations.md#bounded-binary-reads) with the same 16 MiB limit as SHA-256.

<!-- sample: checkout background capture="service:http://[0-9.:]+" -->

```sh
fino crates/fino/examples/checksum-stream/server.luau crates/fino/examples/checksum-stream/service.toml
```

The service prints its loopback URL. In a second terminal, set `service` to that URL and pass it to the client.

<!-- sample: checkout -->

```sh
fino crates/fino/examples/checksum-stream/client.luau "$service"
```

`GET /watch` samples the file every 100 ms and streams JSON records as `checksum` events. The client validates each record's byte count and lowercase SHA-256 digest. After two samples it cancels the request scope, then calls `GET /snapshot` in a fresh scope and reads one record through EOF. The service handles one request at a time. It accepts the snapshot request after a write on the watch connection reports that the client disconnected. If the first sample cannot be read or hashed, the service returns HTTP 503. If a later sample fails, it closes the watch at EOF. Restoring the source makes the next request usable on the same listener. If a queued caller has already disconnected, the service prints `peer disconnected before response` and accepts the next request. Press Ctrl-C in the service terminal to stop listening.

The Rust fixture runs these same entries in two caller-owned VMs. Both grant HTTP and line output. The service VM supplies the TOML through `ctx.fs.read` and each sample through `ctx.fs.read_bounded`. [Service](../crates/fino/examples/checksum-stream/server.luau) · [Client](../crates/fino/examples/checksum-stream/client.luau) · [Embedding test](../crates/fino/tests/checksum_stream.rs) · [Runtime comparison](runtime-compatibility.md#server-sent-events)
