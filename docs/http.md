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
- `http.fetch(ctx, url, options?)` makes one request and returns the whole response as `status`, `headers` and `body`, a byte string. It takes the request options, `timeout` in seconds for the whole request, and `max_bytes` for the response body, which is 16 MiB unless set. A larger body raises and is never cut off. It closes the connection before it returns or raises, and also when its task is cancelled. In a task it lets the scope's other tasks run. Outside a scope it opens its own, and so it does inside `task.with_timeout` called from a task, where the scope's other tasks wait. A redirect is a result with its status unless `max_redirects` is set. An outer `task.with_timeout` applies as well. [Fetch tests](../crates/fino/tests/http_loopback/fetch.rs)
- `http.listen(ctx, scope, port?)` binds `127.0.0.1`. Omit the port or pass zero to allocate one. The server exposes its `url`, `accept()`, and `close()`. Each accepted exchange exposes `method`, `target` (path and query for a normal request), `headers`, and the buffered request `body`. Call `respond(status, headers?)` to start the streamed response. The writer's `write(data)` reports whether it queued all the bytes, and `close()` marks the end of the body. [Listener behaviour](#the-listener)
- The client accepts `http://` and `https://` URLs with ASCII hostnames, IPv4 literals, or bracketed IPv6 literals. Use Punycode for internationalized hostname labels. Default ports are 80 and 443 respectively. Each request opens its own connection.
- Use `task.with_timeout` around a scope for a deadline. Call `scope.cancel()` to cancel its operations. Either path closes owned sockets before returning. Respond to accepted exchanges and close their writers to finish them within a running server scope. The provider allows up to 32 active requests and listeners per context. Provider errors reach Rust as `fino::HttpError` with a `kind`, and HTTP statuses such as `404` appear in the response. [Operation deadlines](task-scheduler.md#operation-deadlines)

The example waits for the client to acknowledge the first response bytes before sending the rest. The tests also use an independent loopback peer to observe disconnection after a deadline and explicit cancellation, then answer a follow-up request on the same peer. [Runnable Luau fixture](../crates/fino/examples/http-loopback.luau) · [CLI and embedding tests](../crates/fino/tests/http_loopback.rs)

## The listener

The listener speaks HTTP/1.1 on the VM's own thread. `accept()` and a writer that is waiting for a slow peer sleep until the listener has work for them, so an idle server uses no CPU.

- Connections persist. A peer can send further requests on the same connection, and pipelined requests are answered in order. `Connection: close` and HTTP/1.0 without `Connection: keep-alive` close the connection after the response, and so does a peer that ends its side after a request. An idle connection closes after 60 seconds. A client that reads a response up to the end of the connection sends `Connection: close`, or it waits for that. Every status line says `HTTP/1.1`, also to an HTTP/1.0 peer.
- `headers` lists the request's fields in the order they arrived, with names in lower case. A name that is repeated has an entry at each of its places.
- `accept()` returns the requests that wait in the order they arrived, at most one at a time from each connection. When it has handed out requests for five milliseconds, the next call waits for one turn of the event loop even if more are there. Timers that are due, the script's other tasks and new connections run in that turn, also while clients send their next requests ahead without pause. When it has handed out several requests and none is left, the next call first looks for new ones itself. It does so for a millisecond after the first of them, and only in a task that is not still inside the `spawn` that started it.
- The listener adds a `Date` field unless the handler sets one.
- A response whose writer closes before its task next waits is sent whole, with a `Content-Length`. When several requests have arrived together, their responses are sent together: a finished response leaves when the response to the last waiting request finishes, or when the script's tasks next wait, whichever comes first. A handler that computes for long without waiting therefore holds back the finished responses of the requests that arrived with its own. A response that finishes with no request waiting is sent at once, and closing the listener sends those that are finished. A response that is still open when the task waits, or that grows past 64 KiB, is sent in chunks as each part is written. An HTTP/1.0 peer gets an unchunked body that ends when the connection closes. A response to `HEAD`, and one with status 204 or 304, carries no body.
- `write(data)` waits while the peer holds more than 256 KiB of unread response, and returns `false` once the peer has gone. A peer that takes no response bytes for sixty seconds is closed. The time runs from the last bytes the peer's system took, which is all the listener can see of what the client reads. That system makes its room known a step at a time: on Linux a full segment or a sixteenth of its receive buffer, which on loopback with default buffers comes to 100 to 200 kB, and to more for a client that reads in bursts. A peer that takes a step within each write timeout is kept however long its response takes. One that is slower looks the same as one that reads nothing and is closed. At the default a steady reader of 10 kB a second is kept, and one of 2 kB a second can be closed. A host with slower clients sets a longer time with `HttpLimits::with_server_write_timeout`. The listener takes a connection's next request only after it has sent the previous response, so a peer that pipelines requests without reading holds one response in memory. A peer that disconnects before its request is accepted is dropped without reaching `accept()`.
- Each listener keeps up to 16,384 connections open. Further peers wait in the operating system's backlog until a connection closes. The listener asks the system for a backlog of 1,024 peers that it has not accepted yet, and the system may allow fewer, as `net.core.somaxconn` sets on Linux. Peers beyond the backlog have their connection attempts retried or refused by the system. A Rust host chooses another bound with `fino::install_http_with_limits(&lua, &ctx, None, HttpLimits::default().with_server_connections(256))`. `HttpLimits` also sets the read, idle and write timeouts. A listener holds up to 256 MiB of response bytes that its peers have not taken yet, counted across its connections. No writer waits for that room: `write` waits for its own peer and for no other, and a write that the peer's socket takes at once never waits. The fuller the listener is, the less it holds for a peer that has stopped taking its response: 256 KiB times the share of the limit that is free. Slow readers, however many, then leave room for peers that read. Finished responses that are held to leave together count toward the limit, and are sent early when it is reached. A response that is still being written then is sent in chunks. When a response still needs room that the listener does not have, it closes the connections that have gone longest without taking anything, as the write timeout would have later, and `write` returns `false` to their handlers. `HttpLimits::with_server_output_buffer` sets another amount. A limit under 128 KiB can be smaller than one write that a socket refuses, which closes that peer.
- A request has ten seconds to deliver its head and ten more for its body. The listener answers what it cannot accept and closes the connection: 400 for malformed requests and for one with both `Content-Length` and `Transfer-Encoding`, 408 for a body that arrives too slowly, 413 for a body over 1 MiB, 414 for a target over 65,534 bytes, and 431 for a head over about 400 KiB or more than 100 header fields. A handler that drops an exchange without responding leaves its peer with a 503. A response whose writer is dropped without `close()`, as when its handler fails after responding, ends where it was. The listener learns of a dropped exchange from Luau's collector. Once Luau has left an exchange untouched for a second or two, with no response to a request or no write to an open response, the listener runs the collector in slices of about a millisecond until it has been through the heap twice. Other work runs between the slices. A slice lasts longer only for the collector's largest single step, which is marking one very large table. An exchange that is still open after a run was not dropped before it, so each run doubles its wait for the next, up to a minute, and the wait is at least eight times as long as the run took. A run serves every open exchange, so a thousand idle streams cost what one does: on a 500 MB heap about a third of a second of CPU a run, five runs in the first eighty seconds and one a minute after that. When a run for new exchanges finds nothing dropped, the listener takes it that handlers need the time, and leaves new exchanges alone twice as long until a run finds something or no exchange is open. A response that has stayed open through several runs can take up to about two minutes to end once its writer is dropped.

[Listener tests](../crates/fino/tests/http_server.rs)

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
