# HTTP with task scopes

`@fino/http` provides a typed HTTP/1.1 client for HTTP and HTTPS and a plain HTTP loopback listener. Both use the task scope for cleanup. The CLI supplies the provider at `ctx.http`. Rust embedders grant that capability explicitly with `fino::install_http(&lua, &ctx)`.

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

The task deadline covers waiting for a lookup slot, resolution, and connection setup. If cancellation or a deadline ends the scope during a system lookup, Fino drops the pending result and closes the HTTP worker. The system lookup may keep running until the OS returns. Fino caps active system lookups at eight per process, including lookups still settling after cancellation. Further lookups wait for a slot within their task deadlines. Lookup failures and empty results raise `dns`. A failure to connect to any resolved address raises `connect`. [Scope and resolver tests](../crates/fino/src/http/resolve/tests.rs)

## HTTPS trust

HTTPS uses TLS 1.2 or 1.3, offers HTTP/1.1 through ALPN, and verifies the certificate chain against a bundled set of WebPKI roots. It checks a DNS subject alternative name for a hostname and an IP subject alternative name for a numeric URL. The CLI's `FINO_HTTP_CA_FILE` environment variable replaces the bundled roots with a PEM certificate bundle. Rust hosts can pass the same bundle to `fino::install_http_with_ca(&lua, &ctx, pem_bytes)`. The caller selects these roots when granting the provider. Requests share the existing task scope and deadline through the handshake. TLS handshake and certificate failures reach Rust as `HttpError` with kind `tls`. Invalid CA bundles fail with kind `tls_config`.

A custom bundle must contain at least one certificate. A malformed certificate rejects the bundle during CLI context creation or host installation.

```sh
FINO_HTTP_CA_FILE=/path/to/ca.pem fino crates/fino/examples/https-client.luau https://localhost:8443/start
```

The test creates its own CA and uses a DNS certificate in the CLI and an IP certificate in an embedded host. Its loopback server redirects before streaming binary bytes. [Runnable Luau fixture](../crates/fino/examples/https-client.luau) · [HTTPS tests](../crates/fino/tests/http_loopback/tls.rs)

## Redirects

```luau
local response = http.request(ctx, scope, url, {max_redirects = 2})
```

`max_redirects` is an integer from 0 through 10 and defaults to 0, which returns the first response. Enabling redirects validates the initial URL as an RFC 3986 URI before connecting. On 301, 302, 303, 307, and 308, the standard provider follows a single `Location` at the same scheme, host, and effective port. Host spelling must match apart from ASCII case. Relative references are resolved against the current URL, and fragments are omitted from requests. Missing `Location` leaves the response available to the caller. Invalid targets, credentials in redirect URLs, cross-origin targets, multiple `Location` fields, and exhausted limits raise a typed `HttpError` with kind `redirect`. [HTTP redirect semantics](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.4)

301 and 302 convert POST to GET. 303 uses GET or keeps HEAD. Those conversions discard the request body and its content-specific headers. 307 and 308 preserve the method and body. Caller headers such as `Authorization` and `Cookie` are replayed on same-origin hops. Fino discards intermediate responses and closes their connections before starting the next hop. The same task scope and deadline cover the entire chain, and the final response still streams through `read`. [Redirect tests](../crates/fino/tests/http_loopback/redirects.rs)
