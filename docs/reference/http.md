<!-- Generated from crates/fino/reference/http.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# http

Make HTTP requests, serve HTTP on the local machine and use WebSockets.

```luau
local http = require("@fino/http")
```

The client speaks HTTP/1.1 to `http://` and `https://` addresses. The servers listen on `127.0.0.1` only, without TLS, so other machines cannot reach them.

To make one request and get the whole response, use `http.fetch`. The other functions take a `scope`, which comes from `task.scope`, and every connection belongs to it. When the scope ends, Fino closes its connections and servers at once. Functions that wait let other tasks in the scope run.

There is no time limit unless you set one. `http.fetch` has the option `timeout`. For the others, put `task.with_timeout` around `task.scope`, as the examples do. It covers everything in the scope: name lookup, connecting, TLS and reading. Inside a running scope, `task.with_timeout` alone does not work, because the functions that take a `scope` cannot wait in it. `http.fetch` works there, but the scope's other tasks stop until it returns.

A script can have 32 requests, client WebSockets and servers open at the same time. A request stops counting when its body has arrived in full or its response is closed.

Errors have the form `@fino/http: KIND: DETAIL`. The kinds that a script meets most are:

- `invalid`: an argument is wrong, such as a malformed URL or a header that you may not set.
- `dns`: the host name was not found.
- `connect`: no address of the host accepted the connection.
- `tls`: the TLS handshake failed, for example because the certificate is not trusted.
- `protocol`: the other side did not answer with valid HTTP.
- `body`: the connection broke while the response body was arriving.
- `timeout`: `http.fetch` had no complete response within `timeout`.
- `too_large`: the response body is larger than `max_bytes` of `http.fetch`.
- `redirect`: a redirect was not allowed. See `max_redirects` in `http.RequestOptions`.
- `closed`: the server, exchange or WebSocket is already closed.
- `busy`: 32 requests, client WebSockets and servers are already open.
- `listen`: the port is in use or not permitted.
- `websocket` and `websocket_handshake`: a WebSocket connection broke, or could not be opened.

A script tells these apart by searching the text of the error. There is no separate field for the kind.

- [`http.request`](#httprequest): Sends a request and returns the response when its status and headers have arrived.
- [`http.fetch`](#httpfetch): Makes one request and returns the whole response: `status`, `headers` and `body`.
- [`http.listen`](#httplisten): Starts an HTTP server on `127.0.0.1` and returns it at once.
- [`http.websocket`](#httpwebsocket): Opens a WebSocket connection to a `ws://` or `wss://` URL and returns it when the handshake is done.
- [`http.listen_websocket`](#httplisten_websocket): Starts a WebSocket server on `127.0.0.1` and returns it at once.
- Types: [`RequestOptions`](#type-requestoptions), [`Response`](#type-response), [`Header`](#type-header), [`FetchOptions`](#type-fetchoptions), [`FetchResult`](#type-fetchresult), [`Server`](#type-server), [`Exchange`](#type-exchange), [`Writer`](#type-writer), [`WebSocket`](#type-websocket), [`WebSocketMessage`](#type-websocketmessage), [`WebSocketListener`](#type-websocketlistener)

## http.request

```luau
http.request(
    ctx: Context,
    scope: task.Scope,
    url: string,
    options: RequestOptions?,
): Response
```

Sends a request and returns the response when its status and headers have arrived. The body is read afterwards, in pieces, with `response.read`. The method is `GET` unless `options.method` says otherwise.

A status such as 404 or 500 is a normal result, so check `response.status`. The function raises when it gets no response at all.

The URL must be absolute, without a user name, password or `#fragment`. A query string is part of the URL. Fino has no function that encodes one, so escape names and values yourself, as `escape` does here. Fino does not do it for you: characters that are not ASCII are sent as their UTF-8 bytes, which not every server accepts, and they raise an error when `max_redirects` is above 0. Write an international host name in Punycode.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function escape(text: string): string
    return (string.gsub(text, "[^%w%-._~]", function(char)
        return string.format("%%%02X", string.byte(char))
    end))
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        -- A server to talk to. It answers with what it received.
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            local exchange = server.accept()
            local reply = {exchange.method .. " " .. exchange.target}
            for _, header in exchange.headers do
                if header.name == "authorization" then
                    table.insert(reply, header.value)
                end
            end
            local writer = exchange.respond(200)
            writer.write(table.concat(reply, "\n"))
            writer.close()
        end)

        local url = server.url .. "/search?q=" .. escape("salt & pepper") .. "&page=" .. escape("2")
        local response = http.request(ctx, scope, url, {
            headers = {
                {name = "Accept", value = "text/plain"},
                {name = "Authorization", value = "Bearer secret"},
            },
        })
        print(response.status)
        local parts: {string} = {}
        for chunk in response.read do
            table.insert(parts, chunk)
        end
        print(table.concat(parts))
    end)
end)
```

Output:

```text
200
GET /search?q=salt%20%26%20pepper&page=2
Bearer secret
```

To send JSON, encode it into `body` and set the `Content-Type` header. Fino does not set that header for you.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            local exchange = server.accept()
            local order = json.decode(exchange.body) :: {item: string, count: number}
            print("server got", exchange.method, order.item, order.count)
            exchange.respond(201, {{name = "Location", value = "/orders/7"}}).close()
        end)

        local response = http.request(ctx, scope, server.url .. "/orders", {
            method = "POST",
            headers = {{name = "Content-Type", value = "application/json"}},
            body = json.encode({item = "tea", count = 3}),
        })
        for _, header in response.headers do
            if header.name == "location" then
                print(response.status, header.value)
            end
        end
    end)
end)
```

Output:

```text
server got	POST	tea	3
201	/orders/7
```

A request body can have up to 1 MiB. A response body has no limit, so count the bytes when you do not trust the server, or use `http.fetch`, which does.

Some details matter when you talk to real servers:

- Each request opens its own connection. Fino sends `Host`, `Connection: close` and, with a body, `Content-Length`. It sends no `User-Agent`, and some servers refuse a request without one.
- Fino does not decompress a body and does not ask for compression.
- Proxy variables such as `HTTPS_PROXY` have no effect.
- HTTPS uses TLS 1.2 or 1.3 and always checks the certificate, against root certificates that are part of Fino and not those of the system. To trust others, set the environment variable `FINO_HTTP_CA_FILE` to a PEM file. It replaces the built-in ones.
- `localhost` always means `127.0.0.1`. Write an IPv6 address in brackets, as in `http://[::1]:8080/`.
- Cancelling a task that waits in `http.request` closes the connection. Once the function has returned, the response stays open when its task is cancelled. While part of its body is unread, it can count toward the limit of 32 until `close` is called or the scope ends.

## http.fetch

```luau
http.fetch(ctx: FetchContext, url: string, options: FetchOptions?): FetchResult
```

Makes one request and returns the whole response: `status`, `headers` and `body`. It needs no scope. The options are those of `http.request`, and two more: `timeout`, the seconds that the whole request may take, and `max_bytes`, the largest response body to accept.

A status such as 404 or 500 is a normal result. So is a redirect, with status 301, 302 and so on, unless `max_redirects` is set. Check `status` before you use `body`. The function raises when it gets no complete response, when `timeout` seconds have passed and when the body is larger than `max_bytes`. It never returns part of a body.

The connection is closed when the function returns or raises, and when its task is cancelled. In a task of a scope, the other tasks go on while it waits, so several tasks can fetch at the same time. They wait when the task calls it inside `task.with_timeout` or in a coroutine of its own. An outer `task.with_timeout` applies too, and the earlier limit counts. For the URL and what Fino sends, see `http.request`.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    -- A server to talk to. It never answers /slow.
    local server = http.listen(ctx, scope)
    scope.spawn(function()
        while true do
            local exchange = server.accept()
            if exchange.target == "/slow" then
                scope.spawn(function()
                    scope.wait(60)
                    exchange.respond(503).close()
                end)
            else
                local writer = exchange.respond(200)
                writer.write(string.rep("x", 5000))
                writer.close()
            end
        end
    end)

    local reply = http.fetch(ctx, server.url, {timeout = 10})
    print(reply.status, #reply.body)
    print(pcall(function() return http.fetch(ctx, server.url, {max_bytes = 1000}) end))
    print(pcall(function() return http.fetch(ctx, server.url .. "/slow", {timeout = 0.2}) end))
    scope.cancel()
end)
```

Output:

```text
200	5000
false	@fino/http: too_large: the response body is larger than 1000 bytes
false	@fino/http: timeout: the response was not complete in 0.2 s
```

## http.listen

```luau
http.listen(ctx: Context, scope: task.Scope, port: number?): Server
```

Starts an HTTP server on `127.0.0.1` and returns it at once. Without `port`, or with 0, the system picks a free port. `server.url` tells you the address. Raises when the port is in use.

The server hands you one request at a time from `server.accept`. There is no routing: compare `exchange.method` and `exchange.target` yourself. Answer each request with `exchange.respond`, then close the writer. The client waits until you do.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function handle(exchange: http.Exchange)
    local path = string.match(exchange.target, "^[^?]*")
    if exchange.method == "GET" and path == "/health" then
        local writer = exchange.respond(200, {{name = "Content-Type", value = "application/json"}})
        writer.write(json.encode({ok = true}))
        writer.close()
    else
        exchange.respond(404).close()
    end
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        scope.spawn(function()
            while true do
                handle(server.accept())
            end
        end)

        for _, path in {"/health?verbose=1", "/other"} do
            local response = http.request(ctx, scope, server.url .. path)
            print(path, response.status, response.read())
        end
        scope.cancel()
    end)
end)
```

Output:

```text
/health?verbose=1	200	{"ok":true}
/other	404	nil
```

A server that keeps running gives each request its own task, so a slow one does not hold up the others. `pcall` matters here: an error that leaves a task ends the whole scope, and the server with it. The second `pcall` is for a client that went away before the answer, which makes `exchange.respond` raise.

The last part of this script sends three requests and stops the server. Leave it out, and the time limit too, for a server that runs until you press Ctrl-C. Use a fixed port then, such as `8080` in place of `0`. After Ctrl-C, Fino closes the server, prints `evaluation interrupted` with a stack trace, and exits with status 130.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function handle(exchange: http.Exchange): (number, string)
    if exchange.method ~= "GET" then
        return 405, "only GET works here"
    elseif exchange.target == "/" then
        return 200, "hello"
    elseif exchange.target == "/broken" then
        error("this handler has a bug", 0)
    end
    return 404, "not found"
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope, 0)
        scope.spawn(function()
            while true do
                local exchange = server.accept()
                scope.spawn(function()
                    local ok, status, body = pcall(handle, exchange)
                    if not ok then
                        print("handler failed:", status)
                        status, body = 500, "internal error"
                    end
                    local headers = {{name = "Content-Type", value = "text/plain; charset=utf-8"}}
                    local sent, writer = pcall(exchange.respond, status, headers)
                    if sent then
                        writer.write(body)
                        writer.close()
                    end
                end)
            end
        end)

        for _, path in {"/", "/broken", "/missing"} do
            local response = http.request(ctx, scope, server.url .. path)
            print(response.status, response.read())
        end
        scope.cancel()
    end)
end)
```

Output:

```text
200	hello
handler failed:	this handler has a bug
500	internal error
404	not found
```

The server has these limits:

- It holds up to 16,384 connections. Further clients wait.
- A client has 10 seconds to send its headers and 10 more to send its body. A request body can have up to 1 MiB. Fino answers a late body with 408 and a larger one with 413, and the script does not see either request.
- A connection stays open for further requests, and closes after 60 seconds without one. A client that reads a response to the end of the connection must send `Connection: close`.
- A client that takes nothing of a response for 60 seconds is disconnected, and `write` returns `false`. One that takes less than about 200 kB a minute can be as well.

When the scope ends or `server.close` is called, Fino hands the finished responses to the system and closes every connection. A short response still arrives. A large one that the client has not read by then is cut off, even after `writer.close`, and so is a response that is not finished. No function waits until the client has everything.

## http.websocket

```luau
http.websocket(ctx: Context, scope: task.Scope, url: string): WebSocket
```

Opens a WebSocket connection to a `ws://` or `wss://` URL and returns it when the handshake is done. The URL follows the same rules as in `http.request`, and `wss://` checks certificates in the same way. You cannot add headers or name a subprotocol.

Raises when the connection or the handshake fails. A server that answers with a normal HTTP status, a redirect included, gives an error of the kind `websocket_handshake`. Cancelling a task that waits in `http.websocket` closes the connection.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local listener = http.listen_websocket(ctx, scope)
        scope.spawn(function()
            local peer = listener.accept()
            peer.send("welcome")
            peer.send("goodbye")
            peer.close()
        end)

        local socket = http.websocket(ctx, scope, listener.url .. "/news")
        for message in socket.receive do
            print(message.type, message.data)
        end
        print("the server closed the connection")
    end)
end)
```

Output:

```text
text	welcome
text	goodbye
the server closed the connection
```

## http.listen_websocket

```luau
http.listen_websocket(ctx: Context, scope: task.Scope, port: number?): WebSocketListener
```

Starts a WebSocket server on `127.0.0.1` and returns it at once. Without `port`, or with 0, the system picks a free port. It is separate from `http.listen`: one port cannot serve both. Raises when the port is in use.

It is for programs and not for web pages. A browser sends an `Origin` header, and the server refuses such a connection with status 403. The server holds up to 8 connections, and further clients wait. A client has 10 seconds to finish the handshake.

Give each connection its own task, and use `pcall` there. A client that disappears without closing the connection makes `receive` raise, and an error that leaves a task ends the whole scope, and the server with it.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function shout(peer: http.WebSocket)
    for message in peer.receive do
        peer.send(string.upper(message.data), message.type == "binary")
    end
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local listener = http.listen_websocket(ctx, scope)
        scope.spawn(function()
            while true do
                local peer = listener.accept()
                scope.spawn(function()
                    pcall(shout, peer)
                    peer.close()
                end)
            end
        end)

        local socket = http.websocket(ctx, scope, listener.url)
        for _, word in {"one", "two"} do
            socket.send(word)
            print(assert(socket.receive()).data)
        end
        socket.close()
        scope.cancel()
    end)
end)
```

Output:

```text
ONE
TWO
```

## Types

### type RequestOptions

Options for `http.request` and `sse.open`. An unknown key raises an error. There is no option for a time limit: use `task.with_timeout`, or `http.fetch` with `timeout`.

Type name in a script: `http.RequestOptions`.

- `method: string?`: the request method, sent as you write it, so use capital letters. Default `"GET"`. `"CONNECT"` raises an error.
- `headers: {Header}?`: the headers to send. See `http.Header` for the names that you may not set. Default: none.
- `body: string?`: the bytes to send, up to 1 MiB. Default: empty.
- `max_redirects: number?`: how many redirects to follow, from 0 to 10. Default 0, which returns the redirect response itself. Fino follows a redirect only to the same scheme, host and port, and raises for any other target, so a redirect from `http://` to `https://` raises. It also raises when there are more redirects than the limit. Status 303 turns every request except `HEAD` into a `GET` without a body, and so do 301 and 302 for a `POST`. Other headers, `Authorization` included, are sent again.

### type Response

A response from `http.request`. Its functions work only until the scope ends and only in tasks of that scope.

Type name in a script: `http.Response`.

- `read status: number`: the status code, such as 200.
- `read headers: {Header}`: the headers, with names in lowercase. A header that was sent twice appears twice, and its values keep their order.
- `read Response.read(size: number?): string?`: waits for data and returns the next piece of the body, or `nil` at the end. A piece has at most `size` bytes, from 1 to 16384, and can be shorter at any point. Default 16384. Raises when the connection breaks before the end of the body.
- `read Response.close(): ()`: drops the rest of the body and closes the connection. You need it only when you stop before the end. `read` returns `nil` afterwards.

### type Header

One header of a request or response. Headers are an array of these tables, not a table with names as keys: `{{name = "Accept", value = "text/plain"}}`.

Fino sets some headers itself. A client in `options.headers` and a server in `exchange.respond` may not set `Host`, `Connection`, `Content-Length`, `Transfer-Encoding`, `Upgrade` or `Trailer`. Doing so raises an error such as `@fino/http: invalid: the transport supplies content-length`.

Type name in a script: `http.Header`.

- `name: string`: the name. Capital letters do not matter when you send. Received names are always in lowercase, so compare with `"content-type"`.
- `value: string`: the value. It cannot contain line breaks.

### type FetchOptions

Options for `http.fetch`. An unknown key raises an error. `method`, `headers`, `body` and `max_redirects` are those of `http.RequestOptions`. `fino check` refuses a variable of type `http.RequestOptions` here, so declare it as `http.FetchOptions`.

Type name in a script: `http.FetchOptions`.

- `method: string?`: the request method. Default `"GET"`.
- `headers: {Header}?`: the headers to send. Default: none.
- `body: string?`: the bytes to send, up to 1 MiB. Default: empty.
- `max_redirects: number?`: how many redirects to follow, from 0 to 10. Default 0, which returns the redirect response itself with its status, such as 302.
- `timeout: number?`: how many seconds the whole request may take, with redirects and the body. A finite number greater than 0. Default: no limit.
- `max_bytes: number?`: the largest response body to accept, in bytes. A whole number from 0. Default 16777216, which is 16 MiB.

### type FetchResult

The whole response from `http.fetch`.

Type name in a script: `http.FetchResult`.

- `read status: number`: the status code, such as 200.
- `read headers: {Header}`: the headers, with names in lowercase. A header that was sent twice appears twice, and its values keep their order.
- `read body: string`: the bytes of the body, or an empty string.

### type Server

A server from `http.listen`.

Type name in a script: `http.Server`.

- `read url: string`: the address, such as `http://127.0.0.1:8080`, without a slash at the end.
- `read Server.accept(): Exchange`: waits for the next request, with its whole body, and returns it. Raises when the server is closed.
- `read Server.close(): ()`: stops the server and closes every connection. Unfinished responses are cut off, and so is what a slow client has not taken yet.

### type Exchange

One request that a server received, and the way to answer it. Answer each one. When the script no longer holds an exchange that it did not answer, the client gets status 503 at some later time.

Type name in a script: `http.Exchange`.

- `read method: string`: the request method, such as `"GET"`.
- `read target: string`: the path and query as the client sent them, such as `/search?q=tea`. Escapes such as `%20` are not decoded. A client that sends a full URL in its request line gives a full URL here.
- `read headers: {Header}`: the request headers in the order they arrived, with names in lowercase. A header that was sent twice appears twice.
- `read body: string`: the whole request body, or an empty string.
- `read Exchange.respond(status: number, headers: {Header}?): Writer`: sends the status and headers and returns a writer for the body. `status` is a whole number from 200 to 599. See `http.Header` for the names that you may not set. Fino adds `Date` and no `Content-Type`. Raises when you call it a second time and when the client has disconnected. An argument error leaves the request open, so you can still answer it.

### type Writer

Sends the body of a response, from `exchange.respond`.

Type name in a script: `http.Writer`.

- `read Writer.write(data: string): boolean`: sends the next piece and waits while the client is slow. Returns `true` when Fino has taken all of `data`, which does not mean that the client has it. Returns `false` when the client has disconnected or the writer is closed, so stop there. It can also return `false` when the response has no body, as for a `HEAD` request.
- `read Writer.close(): ()`: ends the body. Always call it, also when there is no body. Until then the client keeps waiting.

### type WebSocket

An open WebSocket connection, from `http.websocket` or `listener.accept`.

Type name in a script: `http.WebSocket`.

- `read WebSocket.send(data: string, binary: boolean?): ()`: sends one message, up to 1 MiB, and waits until it is written. The message is text and must be UTF-8, unless `binary` is `true`. Raises when the connection is closed.
- `read WebSocket.receive(): WebSocketMessage?`: waits for the next message, or returns `nil` when either side has closed the connection. Raises when the connection breaks without a closing handshake or a message is larger than 1 MiB.
- `read WebSocket.close(): ()`: closes the connection and waits up to 1 second for the other side to confirm. Messages that you have not received are lost. You can call it more than once.

### type WebSocketMessage

One message from `WebSocket.receive`.

Type name in a script: `http.WebSocketMessage`.

- `read type: "text" | "binary"`: `"text"` or `"binary"`.
- `read data: string`: the content. It can be empty.

### type WebSocketListener

A server from `http.listen_websocket`.

Type name in a script: `http.WebSocketListener`.

- `read url: string`: the address, such as `ws://127.0.0.1:8080`. The server accepts every path and does not tell you which one a client used.
- `read WebSocketListener.accept(): WebSocket`: waits for the next client that finishes its handshake and returns the connection. Raises when the listener is closed.
- `read WebSocketListener.close(): ()`: stops the listener and cuts off its connections. `receive` on them raises, for clients as well.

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
- `FetchContext`: `ctx.http.request`, `ctx.http.listen`, `ctx.http.websocket`, `ctx.http.listen_websocket`, `ctx.task.now`, `ctx.task.wait_until`, `ctx.task.with_resources`, `ctx.task.with_timeout`, `ctx.task.events`
