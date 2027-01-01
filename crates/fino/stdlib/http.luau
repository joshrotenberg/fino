--!strict
local task = require("@fino/task")
local check = require("@fino/context-check").check

export type Header = {name: string, value: string}
export type Headers = {Header}
export type RequestOptions = {method: string?, headers: Headers?, body: string?, max_redirects: number?}
-- timeout: how many seconds the whole request may take. Default: no limit.
-- max_bytes: the largest response body to accept. Default 16 MiB.
export type FetchOptions = {
    method: string?,
    headers: Headers?,
    body: string?,
    max_redirects: number?,
    timeout: number?,
    max_bytes: number?,
}
export type FetchResult = {read status: number, read headers: Headers, read body: string}

export type Response = {
    read status: number,
    read headers: Headers,
    read read: (size: number?) -> string?,
    read close: () -> (),
}
export type Writer = {
    read write: (data: string) -> boolean,
    read close: () -> (),
}
export type Exchange = {
    read method: string,
    read target: string,
    read headers: Headers,
    read body: string,
    read respond: (status: number, headers: Headers?) -> Writer,
}
export type Server = {
    read url: string,
    read accept: () -> Exchange,
    read close: () -> (),
}

export type WebSocketMessage = {read type: "text" | "binary", read data: string}
export type WebSocket = {
    read send: (data: string, binary: boolean?) -> (),
    read receive: () -> WebSocketMessage?,
    read close: () -> (),
}
export type WebSocketListener = {
    read url: string,
    read accept: () -> WebSocket,
    read close: () -> (),
}

-- A provider answers each `poll_*` and `try_*` call without blocking. Beside
-- one it may name a host event that fires when the call is worth repeating.
-- The task then sleeps until that event, and otherwise it polls on a timer.
type Event = unknown

type Head = {status: number, headers: Headers}
type Client = {
    read poll_head: () -> Head?,
    read try_read: (size: number?) -> string?,
    read close: () -> (),
    read ready: Event?,
}
type PendingWriter = {
    read try_write: (data: string, offset: number) -> number?,
    read close: () -> (),
    read drained: Event?,
}
type PendingExchange = {
    read method: string,
    read target: string,
    read headers: Headers,
    read body: string,
    read respond: (status: number, headers: Headers?) -> PendingWriter,
}
-- The standard listener's exchange operations, keyed by an exchange number.
-- `take` returns nothing while no request waits, and false when `poll_accept`
-- has an error to report. `begin` returns false when `respond` must decide.
-- The guard ends an exchange that is collected before it finishes.
type Direct = {
    read take: () -> (number | false | nil, string, string, Headers, string, unknown),
    read begin: (id: number, status: number, headers: Headers?) -> boolean,
    read respond: (id: number, status: number, headers: Headers?) -> (),
    read write: (id: number, data: string, offset: number) -> number?,
    read finish: (id: number, guard: unknown) -> (),
    -- Freezes a table this module has just built, for less than
    -- `table.freeze` costs.
    read seal: <T>(T) -> T,
}
type Listener = {
    read url: string,
    read poll_accept: () -> PendingExchange?,
    read close: () -> (),
    read ready: Event?,
    read drained: Event?,
    read direct: Direct?,
}
type PendingSocket = {
    read try_send: (data: string?, binary: boolean) -> (() -> boolean)?,
    read poll_receive: () -> (WebSocketMessage?, boolean),
    read ready: Event?,
}
type PendingHandshake = {read poll_open: () -> PendingSocket?, read close: (() -> ())?, read ready: Event?}
type PendingSocketListener = {
    read url: string,
    read poll_accept: () -> PendingSocket?,
    read close: () -> (),
    read ready: Event?,
}

export type Context = {
    read http: {
        read request: ((owner: unknown, url: string, options: RequestOptions?) -> Client)?,
        read listen: ((owner: unknown, port: number?) -> Listener)?,
        read websocket: ((owner: unknown, url: string) -> PendingHandshake)?,
        read listen_websocket: ((owner: unknown, port: number?) -> PendingSocketListener)?,
    }?,
}
export type FetchContext = Context & task.Context

local POLL = 0.005
local FETCH_LIMIT = 16 * 1024 * 1024

-- `abandon` runs if the task is cancelled while it waits for the event.
local function park(scope: task.Scope, event: Event?, abandon: (() -> ())?)
    if event == nil then
        scope.wait(POLL)
    else
        -- The scheduler takes a host event in place of a duration.
        (scope.wait :: any)(event, abandon)
    end
end

local function await<T>(scope: task.Scope, poll: () -> T?, event: Event?, abandon: (() -> ())?): T
    while true do
        local result = poll()
        if result ~= nil then
            return result
        end
        park(scope, event, abandon)
    end
end

local function request(ctx: Context, scope: task.Scope, url: string, options: RequestOptions?): Response
    check(ctx, "http", "http.request", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local start = assert(provider.request, "host does not provide HTTP requests")
    local client = start(scope.resource_owner(), url, options)
    local ready = client.ready
    -- Nothing else can close the client of a task that is cancelled here.
    local head = await(scope, client.poll_head, ready, client.close)
    return table.freeze({
        status = head.status,
        headers = head.headers,
        read = function(size: number?): string?
            scope.resource_owner()
            while true do
                local data = client.try_read(size)
                if data ~= nil then
                    if #data == 0 then
                        client.close()
                        return nil
                    end
                    return data
                end
                park(scope, ready)
            end
        end,
        close = function()
            scope.resource_owner()
            client.close()
        end,
    })
end

type StartRequest = (owner: unknown, url: string, options: RequestOptions?) -> Client

local function fetchIn(
    scope: task.Scope, start: StartRequest, url: string, options: RequestOptions?, timeout: number?, limit: number
): FetchResult
    local client = start(scope.resource_owner(), url, options)
    local timer: task.Handle? = nil
    local expired = false

    local function release()
        if timer ~= nil then
            timer.cancel()
        end
        client.close()
    end

    local function wait<T>(poll: () -> T?): T
        while true do
            -- A closed client looks like one at the end of its body.
            if expired then
                error(`@fino/http: timeout: the response was not complete in {timeout} s`, 0)
            end
            local result = poll()
            if result ~= nil then
                return result
            end
            park(scope, client.ready, release)
        end
    end

    local ok, result = pcall(function(): FetchResult
        if timeout ~= nil then
            timer = scope.delay(timeout, function()
                expired = true
                -- This wakes the task that waits for the client.
                client.close()
            end)
        end
        local head = wait(client.poll_head)
        local parts: {string} = {}
        local size = 0
        local function read(): string?
            return client.try_read()
        end
        while true do
            local data = wait(read)
            if #data == 0 then
                return table.freeze({status = head.status, headers = head.headers, body = table.concat(parts)})
            end
            size += #data
            if size > limit then
                error(`@fino/http: too_large: the response body is larger than {limit} bytes`, 0)
            end
            table.insert(parts, data)
        end
    end)
    release()
    if not ok then
        error(result, 0)
    end
    return result
end

local function fetch(ctx: FetchContext, url: string, options: FetchOptions?): FetchResult
    check(ctx, "http", "http.fetch", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local start = assert(provider.request, "host does not provide HTTP requests")
    local timeout: number? = nil
    local limit = FETCH_LIMIT
    local requestOptions: RequestOptions? = options
    if type(options) == "table" then
        timeout = options.timeout
        if timeout ~= nil and not (type(timeout) == "number" and timeout > 0 and timeout < math.huge) then
            error("@fino/http: invalid: timeout must be a finite number of seconds greater than 0", 0)
        end
        limit = if options.max_bytes == nil then FETCH_LIMIT else options.max_bytes
        if not (type(limit) == "number" and limit >= 0 and limit % 1 == 0) then
            error("@fino/http: invalid: max_bytes must be a whole number, zero or greater", 0)
        end
        -- The provider checks the others and refuses a name it does not know.
        local rest: any = table.clone(options)
        rest.timeout = nil
        rest.max_bytes = nil
        requestOptions = rest
    end

    -- A task fetches in its own scope, so the scope's other tasks go on. It
    -- cannot wait there from a callback of native code, such as the body of
    -- `task.with_timeout`.
    local running = task.current_scope()
    if running ~= nil and coroutine.isyieldable() then
        return fetchIn(running, start, url, requestOptions, timeout, limit)
    end
    local result: FetchResult? = nil
    task.scope(ctx, function(scope)
        result = fetchIn(scope, start, url, requestOptions, timeout, limit)
    end)
    return assert(result)
end

local function exchangeHandle(scope: task.Scope, exchange: PendingExchange): Exchange
    return table.freeze({
        method = exchange.method,
        target = exchange.target,
        headers = exchange.headers,
        body = exchange.body,
        respond = function(status, headers)
            scope.resource_owner()
            local writer = exchange.respond(status, headers)
            local drained = writer.drained
            return table.freeze({
                write = function(data: string): boolean
                    scope.resource_owner()
                    local offset = 0
                    while offset < #data do
                        local written = writer.try_write(data, offset)
                        if written == nil then
                            return false
                        end
                        offset += written
                        if offset < #data then
                            if written == 0 then
                                park(scope, drained)
                            else
                                scope.wait(0)
                            end
                        end
                    end
                    return true
                end,
                close = function()
                    scope.resource_owner()
                    writer.close()
                end,
            })
        end,
    })
end

-- Serve the standard listener through its exchange numbers. The tables a
-- script sees are the same as `exchangeHandle` builds.
local function directAccept(scope: task.Scope, listener: Listener, direct: Direct, ready: Event): () -> Exchange
    local owner = scope.resource_owner
    local wait = scope.wait
    local drained = listener.drained
    local take, begin, send, finish = direct.take, direct.begin, direct.write, direct.finish
    local seal = direct.seal
    return @native function(): Exchange
        owner()
        while true do
            local id, method, target, headers, body, guard = take()
            if id then
                return seal({
                    method = method,
                    target = target,
                    headers = headers,
                    body = body,
                    respond = @native function(status, fields): Writer
                        owner()
                        if not begin(id, status, fields) then
                            direct.respond(id, status, fields)
                        end
                        return seal({
                            write = @native function(data: string): boolean
                                owner()
                                local offset = 0
                                local size = #data
                                while true do
                                    local written = send(id, data, offset)
                                    if written == nil then
                                        return false
                                    end
                                    offset += written
                                    if offset >= size then
                                        return true
                                    elseif written == 0 then
                                        park(scope, drained)
                                    else
                                        wait(0)
                                    end
                                end
                            end,
                            close = @native function()
                                owner()
                                -- The guard ends the exchange if the script
                                -- drops it. Naming it here keeps it for as
                                -- long as the exchange or its writer lives.
                                finish(id, guard)
                            end,
                        })
                    end,
                })
            elseif id == false then
                local pending = listener.poll_accept()
                if pending ~= nil then
                    return exchangeHandle(scope, pending)
                end
            end
            park(scope, ready)
        end
    end
end

local function listen(ctx: Context, scope: task.Scope, port: number?): Server
    check(ctx, "http", "http.listen", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local bind = assert(provider.listen, "host does not provide an HTTP listener")
    local listener = bind(scope.resource_owner(), port)
    local ready = listener.ready
    local direct = listener.direct
    local accept
    if direct ~= nil and ready ~= nil then
        accept = directAccept(scope, listener, direct, ready)
    else
        function accept(): Exchange
            scope.resource_owner()
            return exchangeHandle(scope, await(scope, listener.poll_accept, ready))
        end
    end
    return table.freeze({
        url = listener.url,
        accept = accept,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

local function websocketHandle(scope: task.Scope, socket: PendingSocket): WebSocket
    local closed = false
    local function write(data: string?, binary: boolean)
        local ready = socket.ready
        local finish = await(scope, function()
            return socket.try_send(data, binary)
        end, ready)
        await(scope, function()
            return if finish() then true else nil
        end, ready)
    end
    return table.freeze({
        send = function(data: string, binary: boolean?)
            scope.resource_owner()
            assert(type(data) == "string", "WebSocket message must be a string")
            write(data, binary == true)
        end,
        receive = function(): WebSocketMessage?
            scope.resource_owner()
            while not closed do
                local message, eof = socket.poll_receive()
                if message ~= nil or eof then
                    return message
                end
                park(scope, socket.ready)
            end
            return nil
        end,
        close = function()
            scope.resource_owner()
            if not closed then
                closed = true
                write(nil, false)
            end
        end,
    })
end

local function websocket(ctx: Context, scope: task.Scope, url: string): WebSocket
    check(ctx, "http", "http.websocket", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local connect = assert(provider.websocket, "host does not provide WebSocket connections")
    local pending = connect(scope.resource_owner(), url)
    return websocketHandle(scope, await(scope, pending.poll_open, pending.ready, pending.close))
end

local function listen_websocket(ctx: Context, scope: task.Scope, port: number?): WebSocketListener
    check(ctx, "http", "http.listen_websocket", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local bind = assert(provider.listen_websocket, "host does not provide a WebSocket listener")
    local listener = bind(scope.resource_owner(), port)
    return table.freeze({
        url = listener.url,
        accept = function(): WebSocket
            scope.resource_owner()
            return websocketHandle(scope, await(scope, listener.poll_accept, listener.ready))
        end,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

return table.freeze({request = request, fetch = fetch, listen = listen, websocket = websocket, listen_websocket = listen_websocket})
