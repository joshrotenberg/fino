--!strict
local task = require("@fino/task-types")
local check = require("@fino/context-check").check

export type Address = {read ip: string, read port: number}
export type ConnectOptions = {read tls: boolean?, read ttl: number?}
export type Stream = {
    read local_address: Address,
    read remote_address: Address,
    read read: (size: number?) -> string?,
    read write: (data: string) -> (),
    read shutdown_write: () -> (),
    read close: () -> (),
}
export type Listener = {
    read address: Address,
    read accept: () -> Stream,
    read close: () -> (),
}

type PendingStream = {
    read local_address: Address,
    read remote_address: Address,
    read try_read: (size: number?) -> string?,
    read try_write: (data: string, offset: number) -> number?,
    read try_flush: (() -> boolean)?,
    read shutdown_write: () -> boolean?,
    read close: () -> (),
}
type PendingConnection = {read poll_connect: () -> PendingStream?, read close: () -> ()}
type PendingListener = {
    read address: Address,
    read poll_accept: () -> PendingStream?,
    read close: () -> (),
}
export type Context = {
    read tcp: {
        read connect: ((owner: unknown, host: string, port: number, tls: boolean?, ttl: number?) -> PendingConnection)?,
        read listen: ((owner: unknown, port: number?) -> PendingListener)?,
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

local function idle(worker: thread?): boolean
    return worker == nil or coroutine.status(worker) == "dead"
end

local function streamHandle(scope: task.Scope, socket: PendingStream): Stream
    local reader: thread? = nil
    local writer: thread? = nil

    local function readOnce(size: number?): string?
        local data = await(scope, function()
            return socket.try_read(size)
        end)
        return if #data == 0 then nil else data
    end

    local function writeAll(data: string)
        local offset = 0
        repeat
            local written = socket.try_write(data, offset)
            if written ~= nil then
                offset += written
            end
            if offset < #data then
                scope.wait(if written == nil then POLL else 0)
            end
        until offset == #data
        local flush = socket.try_flush
        if flush ~= nil then
            while not flush() do
                scope.wait(POLL)
            end
        end
    end

    return table.freeze({
        local_address = socket.local_address,
        remote_address = socket.remote_address,
        read = function(size: number?): string?
            scope.resource_owner()
            assert(idle(reader), "TCP stream already has a pending read")
            reader = coroutine.running()
            local ok, result = pcall(readOnce, size)
            reader = nil
            if not ok then
                error(result, 0)
            end
            return result
        end,
        write = function(data: string)
            scope.resource_owner()
            assert(type(data) == "string", "TCP data must be a string")
            assert(idle(writer), "TCP stream already has a pending write")
            writer = coroutine.running()
            local ok, failure = pcall(writeAll, data)
            writer = nil
            if not ok then
                error(failure, 0)
            end
        end,
        shutdown_write = function()
            scope.resource_owner()
            assert(idle(writer), "TCP stream already has a pending write")
            writer = coroutine.running()
            local ok, failure = pcall(function()
                while socket.shutdown_write() == false do
                    scope.wait(POLL)
                end
            end)
            writer = nil
            if not ok then
                error(failure, 0)
            end
        end,
        close = function()
            scope.resource_owner()
            socket.close()
        end,
    })
end

local function connect(ctx: Context, scope: task.Scope, host: string, port: number, options: ConnectOptions?): Stream
    check(ctx, "tcp", "tcp.connect", true)
    local provider = assert(ctx.tcp, "host does not provide TCP")
    local dial = assert(provider.connect, "host does not provide TCP connections")
    assert(options == nil or type(options) == "table", "TCP connect options must be a table")
    local tls = if options ~= nil then options.tls else nil
    local ttl = if options ~= nil then options.ttl else nil
    local pending = dial(scope.resource_owner(), host, port, tls, ttl)
    local dialer = coroutine.running()
    local cleanup = scope.spawn(function()
        while coroutine.status(dialer) ~= "dead" do
            scope.wait(POLL)
        end
        pending.close()
    end)
    local ok, stream = pcall(function() return await(scope, pending.poll_connect) end)
    cleanup.cancel()
    if not ok then
        pcall(pending.close)
        error(stream, 0)
    end
    return streamHandle(scope, stream)
end

local function listen(ctx: Context, scope: task.Scope, port: number?): Listener
    check(ctx, "tcp", "tcp.listen", true)
    local provider = assert(ctx.tcp, "host does not provide TCP")
    local bind = assert(provider.listen, "host does not provide TCP listeners")
    local listener = bind(scope.resource_owner(), port)
    return table.freeze({
        address = listener.address,
        accept = function(): Stream
            scope.resource_owner()
            return streamHandle(scope, await(scope, listener.poll_accept))
        end,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

return table.freeze({connect = connect, listen = listen})
