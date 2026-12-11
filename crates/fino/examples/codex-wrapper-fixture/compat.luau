--!nonstrict
-- Only the libuv and JSON operations exercised by the pinned synthetic peers.
local json = require("@fino/json")

local POLL_SECONDS = 0.002

local function bind(ctx, scope, python, work, wrapperModule, stats)
    local peers = {
        [work .. "/fake-cli.py"] = true,
        [work .. "/fake-resident.py"] = true,
        [work .. "/interrupt-peer.py"] = true,
    }
    local descriptor, children, endpoints = 0, {}, {}
    local uv = {}
    local function queue(fn)
        return scope.defer(fn)
    end

    -- Fixture handles defer their close callbacks on the same Fino scope.
    local function handle(onClose)
        local h = {closed = false}
        function h:is_closing() return self.closed end
        function h:close(callback)
            if self.closed then return end
            self.closed = true
            if onClose then onClose() end
            if callback then queue(callback) end
        end
        return h
    end
    local function scheduled()
        local pending
        local h = handle(function()
            if pending then
                pending.cancel()
                pending = nil
            end
        end)
        function h:stop()
            if pending then
                pending.cancel()
                pending = nil
            end
            return true
        end
        function h:arm(delay, callback)
            assert(not self.closed)
            self:stop()
            pending = scope.delay(delay, function()
                pending = nil
                if not self.closed then callback() end
            end)
            return true
        end
        return h
    end
    function uv.new_timer()
        local h = scheduled()
        function h:start(ms, repeatMs, callback)
            assert(repeatMs == 0, "only one-shot timers")
            return self:arm(ms / 1000, callback)
        end
        return h
    end
    function uv.new_prepare()
        local h = scheduled()
        function h:start(callback) return self:arm(0, callback) end
        return h
    end
    -- Emulate the wrapper’s writable notification with a scheduled retry.
    function uv.new_poll(id)
        assert(endpoints[id])
        local h = scheduled()
        function h:start(events, callback)
            assert(events == "w")
            stats.writable_retries += 1
            return self:arm(POLL_SECONDS, function() callback(nil, "w") end)
        end
        return h
    end
    function uv.new_pipe()
        local pipe
        pipe = handle(function()
            if pipe.descriptor then
                endpoints[pipe.descriptor] = nil
                pipe.raw.close_stdin()
            end
        end)
        function pipe:fileno() return assert(self.descriptor) end
        function pipe:shutdown(callback)
            self.raw.close_stdin()
            queue(callback)
            return true
        end
        function pipe:read_start(callback)
            assert(self.read and not self.closed)
            queue(function()
                while not self.closed do
                    local chunk = self.read()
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
        return pipe
    end
    function uv.spawn(binary, options, onExit)
        assert(peers[binary] and options.cwd == work, "only staged synthetic peers are allowed")
        assert(options.detached)
        local env = {}
        for _, assignment in ipairs(options.env) do
            local key, value = assignment:match("^([^=]+)=(.*)$")
            env[key] = value
        end
        local argv = {python, "-B", binary}
        for _, argument in ipairs(options.args) do table.insert(argv, argument) end
        local child = ctx.process.spawn(scope.resource_owner(), argv, {cwd = options.cwd, env = env})
        children[child.pid] = child
        stats.termSentAt[child.pid] = nil
        stats.spawned += 1
        local stdin, stdout, stderr = table.unpack(options.stdio)
        descriptor += 1
        stdin.descriptor, stdin.raw = descriptor, child
        endpoints[descriptor] = child
        stdout.read, stderr.read = child.try_read_stdout, child.try_read_stderr
        local h = handle()
        function h:kill(signal) return uv.kill(-child.pid, signal) end
        queue(function()
            while true do
                local status = child.try_wait()
                if status then
                    children[child.pid] = nil
                    stats.reaped += 1
                    onExit(status.signal and 0 or status.status, status.signal or 0)
                    return
                end
                scope.wait(POLL_SECONDS)
            end
        end)
        return h, child.pid
    end
    function uv.kill(pid, signal)
        local target = math.abs(pid)
        local child = children[target]
        if child and child.signal(signal:sub(4):upper()) then
            if signal == "sigterm" then
                stats.termSentAt[target] = ctx.task.now()
            end
            return true
        end
        return nil, "ESRCH: process group no longer owned"
    end
    function uv.hrtime() return ctx.task.now() * 1e9 end
    function uv.cwd() return work end
    function uv.os_uname() return {sysname = "POSIX"} end
    function uv.os_environ() return {} end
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

    local function markObjects(value)
        if type(value) ~= "table" or value == json.null then return end
        if not json.is_array(value) then
            setmetatable(value, {__jsontype = "object"})
        end
        for _, nested in pairs(value) do markObjects(nested) end
    end

    return {
        luv = uv,
        dkjson = {
            null = json.null,
            encode = json.encode,
            decode = function(text, index, null)
                assert(index == 1 and null == json.null)
                local ok, value = pcall(json.decode, text)
                if not ok then return nil, 1, tostring(value) end
                markObjects(value)
                return value, #text + 1
            end,
        },
        [wrapperModule .. ".posix_stdin"] = native,
    }
end

return {bind = bind}
