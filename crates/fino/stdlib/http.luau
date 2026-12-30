--!strict
local task = require("@fino/task-types")
local check = require("@fino/context-check").check

export type Header = {name: string, value: string}
export type Headers = {Header}
export type RequestOptions = {method: string?, headers: Headers?, body: string?, max_redirects: number?}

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

type Head = {status: number, headers: Headers}
type Client = {
    read poll_head: () -> Head?,
    read try_read: (size: number?) -> string?,
    read close: () -> (),
}
type PendingWriter = {
    read try_write: (data: string, offset: number) -> number?,
    read close: () -> (),
}
type PendingExchange = {
    read method: string,
    read target: string,
    read headers: Headers,
    read body: string,
    read respond: (status: number, headers: Headers?) -> PendingWriter,
}
type Listener = {
    read url: string,
    read poll_accept: () -> PendingExchange?,
    read close: () -> (),
}
type PendingSocket = {
    read try_send: (data: string?, binary: boolean) -> (() -> boolean)?,
    read poll_receive: () -> (WebSocketMessage?, boolean),
}
type PendingHandshake = {read poll_open: () -> PendingSocket?}
type PendingSocketListener = {
    read url: string,
    read poll_accept: () -> PendingSocket?,
    read close: () -> (),
}

export type Context = {
    read http: {
        read request: ((owner: unknown, url: string, options: RequestOptions?) -> Client)?,
        read listen: ((owner: unknown, port: number?) -> Listener)?,
        read websocket: ((owner: unknown, url: string) -> PendingHandshake)?,
        read listen_websocket: ((owner: unknown, port: number?) -> PendingSocketListener)?,
    }?,
}

local POLL = 0.005

local function await<T>(scope: task.Scope, poll: () -> T?): T
    while true do
        local result = poll()
        if result ~= nil then
            return result
        end
        scope.wait(POLL)
    end
end

local function request(ctx: Context, scope: task.Scope, url: string, options: RequestOptions?): Response
    check(ctx, "http", "http.request", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local start = assert(provider.request, "host does not provide HTTP requests")
    local client = start(scope.resource_owner(), url, options)
    local head = await(scope, client.poll_head)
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
                scope.wait(POLL)
            end
        end,
        close = function()
            scope.resource_owner()
            client.close()
        end,
    })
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
                            scope.wait(if written == 0 then POLL else 0)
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

local function listen(ctx: Context, scope: task.Scope, port: number?): Server
    check(ctx, "http", "http.listen", true)
    local provider = assert(ctx.http, "host does not provide HTTP")
    local bind = assert(provider.listen, "host does not provide an HTTP listener")
    local listener = bind(scope.resource_owner(), port)
    return table.freeze({
        url = listener.url,
        accept = function(): Exchange
            scope.resource_owner()
            return exchangeHandle(scope, await(scope, listener.poll_accept))
        end,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

local function websocketHandle(scope: task.Scope, socket: PendingSocket): WebSocket
    local closed = false
    local function write(data: string?, binary: boolean)
        local finish = await(scope, function()
            return socket.try_send(data, binary)
        end)
        await(scope, function()
            return if finish() then true else nil
        end)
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
                scope.wait(POLL)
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
    return websocketHandle(scope, await(scope, pending.poll_open))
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
            return websocketHandle(scope, await(scope, listener.poll_accept))
        end,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

return table.freeze({request = request, listen = listen, websocket = websocket, listen_websocket = listen_websocket})
