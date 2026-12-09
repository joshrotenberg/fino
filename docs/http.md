# HTTP with task scopes

`@fino/http` provides a typed HTTP/1.1 client and a loopback server. Both use the task scope for cleanup. The CLI supplies the provider at `ctx.http`. Rust embedders grant that capability explicitly with `fino::install_http(&lua, &ctx)`.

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
- Request options are `method` (default `GET`), `headers`, and `body`. Headers are an array of `{name, value}` pairs, with duplicates represented as separate entries. Request and response bodies are byte strings. Requests have a 1 MiB body limit, and the provider supplies Host, connection, and framing headers.
- `http.listen(ctx, scope, port?)` binds `127.0.0.1`. Omit the port or pass zero to allocate one. The server exposes its `url`, `accept()`, and `close()`. Each accepted exchange exposes `method`, `target` (path and query for a normal request), `headers`, and the buffered request `body`. Call `respond(status, headers?)` to start the streamed response. The writer's `write(data)` reports whether it queued all the bytes, and `close()` marks the end of the body. Each listener reads up to eight connections concurrently, with ten-second limits on receiving request headers and bodies.
- The client grant allows outbound plain `http://` requests to IPv4 or bracketed IPv6 literals and to `localhost`, with port 80 as the default. `localhost` resolves to IPv4 loopback. Each request opens its own connection. DNS, redirects, and TLS are later work.
- Use `task.with_timeout` around a scope for a deadline. Call `scope.cancel()` to cancel its operations. Either path closes owned sockets before returning. Respond to accepted exchanges and close their writers to finish them within a running server scope. The provider allows up to 32 active requests and listeners per context. Provider errors reach Rust as `fino::HttpError` with a `kind`, and HTTP statuses such as `404` appear in the response. [Operation deadlines](task-scheduler.md#operation-deadlines)

The example waits for the client to acknowledge the first response bytes before sending the rest. The tests also use an independent loopback peer to observe disconnection after a deadline and explicit cancellation, then answer a follow-up request on the same peer. [Runnable Luau fixture](../crates/fino/examples/http-loopback.luau) · [CLI and embedding tests](../crates/fino/tests/http_loopback.rs)
