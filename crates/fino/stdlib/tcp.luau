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

-- A provider answers each `poll_*` and `try_*` call without blocking. Beside
-- one it may name a host event that fires when the call is worth repeating.
-- The task then sleeps until that event, and otherwise it polls on a timer.
type Event = unknown

type PendingStream = {
    read readable: Event?,
    read writable: Event?,
    read local_address: Address,
    read remote_address: Address,
    read try_read: (size: number?) -> string?,
    read try_write: (data: string, offset: number) -> number?,
    read try_flush: (() -> boolean)?,
    read shutdown_write: () -> boolean?,
    read close: () -> (),
}
type PendingConnection = {read poll_connect: () -> PendingStream?, read close: () -> (), read ready: Event?}
type PendingListener = {
    read address: Address,
    read poll_accept: () -> PendingStream?,
    read close: () -> (),
    read ready: Event?,
}
export type Context = {
    read tcp: {
        read connect: ((owner: unknown, host: string, port: number, tls: boolean?, ttl: number?) -> PendingConnection)?,
        read listen: ((owner: unknown, port: number?) -> PendingListener)?,
    }?,
}

local POLL = 0.005

-- Wait for a provider's host event, or poll on a timer when it names none.
-- `abandon` runs if the task is cancelled while it waits for the event.
local function park(scope: task.Scope, event: Event?, abandon: (() -> ())?)
    if event == nil then
        scope.wait(POLL)
    else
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

local function idle(worker: thread?): boolean
    return worker == nil or coroutine.status(worker) == "dead"
end

local function streamHandle(scope: task.Scope, socket: PendingStream): Stream
    local reader: thread? = nil
    local writer: thread? = nil

    local function readOnce(size: number?): string?
        local data = await(scope, function()
            return socket.try_read(size)
        end, socket.readable)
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
                if written == nil then
                    park(scope, socket.writable)
                else
                    scope.wait(0)
                end
            end
        until offset == #data
        local flush = socket.try_flush
        if flush ~= nil then
            while not flush() do
                park(scope, socket.writable)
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
                    park(scope, socket.writable)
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
    if options ~= nil then
        -- A misspelled `tls` must not connect without encryption.
        for key in next, options :: {[unknown]: unknown} do
            if key ~= "tls" and key ~= "ttl" then
                error(`tcp.connect: unknown option {tostring(key)}, expected tls or ttl`, 2)
            end
        end
    end
    local tls = if options ~= nil then options.tls else nil
    local ttl = if options ~= nil then options.ttl else nil
    local pending = dial(scope.resource_owner(), host, port, tls, ttl)
    local ready = pending.ready
    local ok, stream
    if ready ~= nil then
        -- The scheduler closes the dial if this task is cancelled meanwhile.
        ok, stream = pcall(await, scope, pending.poll_connect, ready, pending.close)
    else
        local dialer = coroutine.running()
        local cleanup = scope.spawn(function()
            while coroutine.status(dialer) ~= "dead" do
                scope.wait(POLL)
            end
            pending.close()
        end)
        ok, stream = pcall(await, scope, pending.poll_connect)
        cleanup.cancel()
    end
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
            return streamHandle(scope, await(scope, listener.poll_accept, listener.ready))
        end,
        close = function()
            scope.resource_owner()
            listener.close()
        end,
    })
end

return table.freeze({connect = connect, listen = listen})
