# HTTP requests and servers

`@fino/http` sends requests over HTTP and HTTPS and can run a small server on your own machine.

Every function, option and limit: [`http`](../reference/http.md) and [`sse`](../reference/sse.md) in the module reference.

## Fetch a URL

A request belongs to a task scope, which closes the connection at the end. `task.with_timeout` limits the whole job, because there is no time limit of its own. Copy the `fetch` function below as it is and change what follows it.

<!-- sample: file=fetch.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local function fetch(url: string, options: http.RequestOptions?): (number, string)
    local status, parts = 0, {}
    task.with_timeout(ctx, 10, function()
        task.scope(ctx, function(scope)
            local response = http.request(ctx, scope, url, options)
            status = response.status
            for chunk in response.read do
                table.insert(parts, chunk)
            end
        end)
    end)
    return status, table.concat(parts)
end

local url = argv[1] or error("usage: fino fetch.luau URL", 0)
local status, body = fetch(url, {
    headers = {{name = "User-Agent", value = "fetch.luau"}},
    max_redirects = 5,
})
if status ~= 200 then
    error(`{url} returned status {status}`, 0)
end
print(body)
```

To try it without the internet, use this small server. Start it in one terminal.

<!-- sample: file=server.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local function answer(exchange: http.Exchange)
    local path = string.match(exchange.target, "^[^?]*")
    if exchange.method == "GET" and path == "/tea" then
        local writer = exchange.respond(200, {{name = "Content-Type", value = "application/json"}})
        writer.write(json.encode({name = "green tea", price = 4.5}))
        writer.close()
    elseif path == "/old-tea" then
        exchange.respond(302, {{name = "Location", value = "/tea"}}).close()
    elseif exchange.method == "POST" and path == "/orders" then
        local order = json.decode(exchange.body) :: {item: string}
        local writer = exchange.respond(201)
        writer.write("ordered " .. order.item)
        writer.close()
    else
        exchange.respond(404).close()
    end
end

task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, tonumber(argv[1]))
    print("listening on " .. server.url)
    while true do
        local exchange = server.accept()
        scope.spawn(function()
            -- Without pcall, an error in one request would stop the server.
            local ok, reason = pcall(answer, exchange)
            if not ok then
                print("request failed: " .. tostring(reason))
            end
        end)
    end
end)
```

<!-- sample: background capture="url:http://[0-9.:]+" -->

```sh
fino server.luau
```

Without a port number it picks a free port and prints the address. Press Ctrl-C to stop it. In a second terminal, put that address into a variable, for example `url=http://127.0.0.1:43127`, and fetch a page.

```sh
fino fetch.luau "$url/tea"
```

<!-- sample: output -->

```text
{"name":"green tea","price":4.5}
```

A status such as 404 is a normal result, so the script checks it.

<!-- sample: fails=1 -->

```sh
fino fetch.luau "$url/coffee"
```

<!-- sample: stderr -->

```text
runtime error: http://127.0.0.1:.../coffee returned status 404
stack traceback:
...
```

## Follow redirects

Without `max_redirects`, a redirect is a normal result with a status such as 302, and the body is not the page you want. The `fetch` call above follows up to five.

```sh
fino fetch.luau "$url/old-tea"
```

<!-- sample: output -->

```text
{"name":"green tea","price":4.5}
```

Fino follows a redirect only to the same scheme, host and port. A redirect from `http://` to `https://`, or from `example.com` to `www.example.com`, raises `redirect crosses the request origin`. Request the final address instead.

## Send JSON and read JSON

Encode the body and set the `Content-Type` header. Fino does not set it for you. Read a password or token from the environment, so that it is not in the script.

<!-- sample: file=order.luau -->

```luau
--!strict
-- fino: script
local env = require("@fino/env")
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local base = argv[1] or error("usage: fino order.luau URL", 0)
local token = env.get(ctx, "API_TOKEN") or error("set API_TOKEN", 0)

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local function read_body(response: http.Response): string
            local parts: {string} = {}
            for chunk in response.read do
                table.insert(parts, chunk)
            end
            return table.concat(parts)
        end

        local tea = json.decode(read_body(http.request(ctx, scope, base .. "/tea"))) :: {name: string}
        local response = http.request(ctx, scope, base .. "/orders", {
            method = "POST",
            headers = {
                {name = "Content-Type", value = "application/json"},
                {name = "Authorization", value = "Bearer " .. token},
            },
            body = json.encode({item = tea.name}),
        })
        print(response.status, read_body(response))
    end)
end)
```

```sh
API_TOKEN=secret fino order.luau "$url"
```

<!-- sample: output -->

```text
201	ordered green tea
```

## Put a value in a URL

Escape each value before you join it to the URL. A space, `&` or `#` would otherwise change the meaning of the rest.

```luau
--!strict
local function escape(value: string): string
    return (string.gsub(value, "[^%w%-._~]", function(byte)
        return string.format("%%%02X", string.byte(byte))
    end))
end

print("http://127.0.0.1:8080/search?q=" .. escape("tea & cakes, 5 €"))
```

<!-- sample: output -->

```text
http://127.0.0.1:8080/search?q=tea%20%26%20cakes%2C%205%20%E2%82%AC
```

## Things to know

- Fino sends no `User-Agent` header. Some servers refuse a request without one.
- A query string is part of the URL, and Fino has no function to encode one. Use the function in [Put a value in a URL](#put-a-value-in-a-url).
- `http.request` raises when it gets no response, for example because the host name is unknown. Use `pcall` to handle that. [Errors](errors.md)
- The server listens on `127.0.0.1` only, so other machines cannot reach it.
- Fino does not use the `HTTP_PROXY` and `HTTPS_PROXY` variables.
- HTTPS certificates are checked against roots that are part of Fino. `FINO_HTTP_CA_FILE` replaces them.

[HTTP in detail](../http.md) covers limits, redirects, WebSockets and server-sent events. The cookbook has a [finished fetch script](../../crates/fino/examples/cookbook/http-fetch.luau) with a size limit.
