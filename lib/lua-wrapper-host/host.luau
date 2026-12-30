--!nonstrict
-- Process, timer and JSON compatibility for Lua clients using Fino task scopes.
local json = require("@fino/json")
local task = require("@fino/task")
local process = require("@fino/process")

local POLL_SECONDS = 0.002

export type SpawnOptions = {
    read cwd: string?,
    read env: {[string]: string},
}

export type Settings = {
    read cwd: string,
    read environment: {[string]: string}?,
    read spawn: (task.Scope, string, {string}, SpawnOptions) -> process.LivePipes,
}

local function scopedBindings(ctx: task.Context, scope: task.Scope, settings: Settings)
    local descriptor, children, endpoints = 0, {}, {}
    local pipes = setmetatable({}, {__mode = "k"})
    local uv = {}

    local function checkOwner()
        assert(task.current_scope() == scope, "Lua wrapper host resource belongs to another scope")
    end
    local function queue(fn)
        return scope.defer(fn)
    end

    -- Handle operations use their captured state, including when detached from
    -- the handle table or invoked with a different receiver.
    local function handle(onClose)
        local closed = false
        local h = {}
        local function isClosed()
            return closed
        end
        function h:is_closing()
            checkOwner()
            return isClosed()
        end
        function h:close(callback)
            checkOwner()
            if isClosed() then return end
            closed = true
            if onClose then onClose() end
            if callback then queue(callback) end
        end
        return h, isClosed
    end

    local function scheduled()
        local pending
        local function stop()
            if pending then
                pending.cancel()
                pending = nil
            end
        end
        local h, isClosed = handle(stop)
        function h:stop()
            checkOwner()
            stop()
            return true
        end
        local function arm(delay, callback)
            checkOwner()
            assert(not isClosed())
            stop()
            pending = scope.delay(delay, function()
                pending = nil
                if not isClosed() then callback() end
            end)
            return true
        end
        return h, arm
    end

    function uv.new_timer()
        local h, arm = scheduled()
        function h:start(ms, repeatMs, callback)
            assert(repeatMs == 0, "only one-shot timers")
            return arm(ms / 1000, callback)
        end
        return table.freeze(h)
    end
    function uv.new_prepare()
        local h, arm = scheduled()
        function h:start(callback) return arm(0, callback) end
        return table.freeze(h)
    end
    -- Emulate the wrapper’s writable notification with a scheduled retry.
    function uv.new_poll(id)
        assert(endpoints[id])
        local h, arm = scheduled()
        function h:start(events, callback)
            assert(events == "w")
            return arm(POLL_SECONDS, function() callback(nil, "w") end)
        end
        return table.freeze(h)
    end
    function uv.new_pipe()
        local state = {}
        local pipe, isClosed = handle(function()
            if state.descriptor then
                endpoints[state.descriptor] = nil
                state.child.close_stdin()
            end
        end)
        pipes[pipe] = state
        function pipe:fileno()
            checkOwner()
            return assert(state.descriptor)
        end
        function pipe:shutdown(callback)
            checkOwner()
            state.child.close_stdin()
            queue(callback)
            return true
        end
        function pipe:read_start(callback)
            checkOwner()
            assert(state.read and not isClosed())
            queue(function()
                while not isClosed() do
                    local chunk = state.read()
                    if chunk == nil then
                        scope.wait(POLL_SECONDS)
                    elseif chunk == "" then
                        callback(nil, nil)
                        return
                    else
                        callback(nil, chunk)
                    end
                end
            end)
            return true
        end
        return table.freeze(pipe)
    end

    function uv.spawn(binary, options, onExit)
        assert(options.detached)
        local env = {}
        for _, assignment in ipairs(options.env) do
            local key, value = assignment:match("^([^=]+)=(.*)$")
            env[key] = value
        end
        local input, output, errorPipe = table.unpack(options.stdio)
        local stdin, stdout, stderr = pipes[input], pipes[output], pipes[errorPipe]
        assert(stdin and stdout and stderr, "Lua wrapper host pipes must belong to the spawning scope")
        local child = settings.spawn(scope, binary, options.args, {cwd = options.cwd, env = env})
        children[child.pid] = child
        descriptor += 1
        stdin.descriptor, stdin.child = descriptor, child
        endpoints[descriptor] = child
        stdout.read, stderr.read = child.try_read_stdout, child.try_read_stderr
        local h = handle()
        function h:kill(signal) return uv.kill(-child.pid, signal) end
        queue(function()
            while true do
                local status = child.try_wait()
                if status then
                    children[child.pid] = nil
                    onExit(status.signal and 0 or status.status, status.signal or 0)
                    return
                end
                scope.wait(POLL_SECONDS)
            end
        end)
        return table.freeze(h), child.pid
    end
    function uv.kill(pid, signal)
        local target = math.abs(pid)
        local child = children[target]
        local send = child and child.signal
        if send and send(signal:sub(4):upper() :: process.SignalName) then
            return true
        end
        return nil, "ESRCH: process group no longer owned"
    end
    function uv.hrtime() return ctx.task.now() * 1e9 end
    function uv.cwd() return settings.cwd end
    function uv.os_uname() return {sysname = "POSIX"} end
    function uv.os_environ() return if settings.environment then table.clone(settings.environment) else {} end
    function uv.loop_mode() return "fino" end

    local native = {supported = true}
    function native.send(id, text, offset)
        local child = assert(endpoints[id])
        local ok, count = pcall(child.try_write, text, offset)
        if not ok then
            local problem = tostring(count)
            if problem:find("Broken pipe", 1, true) or problem:find("broken pipe", 1, true) then
                return nil, "EPIPE: " .. problem
            end
            return nil, "EIO: " .. problem
        end
        if count == 0 then return nil, "EAGAIN: retry scoped stdin" end
        return count
    end

    -- A wrapper may save a method rather than keep looking it up on the module.
    -- Keep that method's resource authority tied to the scope that supplied it.
    local function guard(method)
        return function(...)
            checkOwner()
            return method(...)
        end
    end
    for _, family in {uv, native} do
        for name, member in family do
            if type(member) == "function" then
                family[name] = guard(member)
            end
        end
    end
    return {luv = uv, stdin = native}
end

local function markObjects(value)
    if type(value) ~= "table" or value == json.null then return end
    if not json.is_array(value) then
        setmetatable(value, {__jsontype = "object"})
    end
    for _, nested in pairs(value) do markObjects(nested) end
end

local dkjson = table.freeze({
    null = json.null,
    encode = json.encode,
    decode = function(text, index, null)
        assert(index == 1 and null == json.null)
        local ok, value = pcall(json.decode, text)
        if not ok then return nil, 1, tostring(value) end
        markObjects(value)
        return value, #text + 1
    end,
})

local active = {}

local function runScope(ctx: task.Context, settings: Settings, body: (task.Scope) -> ()): task.Status
    local ownedScope: task.Scope? = nil
    local ok, result = pcall(task.scope, ctx, function(scope)
        ownedScope = scope
        active[scope] = scopedBindings(ctx, scope, settings)
        body(scope)
    end)
    if ownedScope then
        active[ownedScope] = nil
    end
    if not ok then error(result, 0) end
    return result
end

local function proxy(name)
    local metatable = table.freeze({
        __index = function(_, key)
            local scope = task.current_scope()
            local bindings = assert(scope and active[scope], "Lua wrapper host requires an active wrapper scope")
            return bindings[name][key]
        end,
    })
    return table.freeze(setmetatable({}, metatable))
end

return table.freeze({scope = runScope, luv = proxy("luv"), stdin = proxy("stdin"), dkjson = dkjson})
