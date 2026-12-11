--!nonstrict
local wrapperHost = require("@fino/lua-wrapper-host")
local function await(controls, ready)
    while not ready() do
        controls.wait(0.002)
    end
end
local function settle(scope, start)
    local done, failure, result = false, nil, nil
    local op = start(function(err, value)
        failure, result, done = err, value, true
    end)
    await(scope, function() return done end)
    if op and op.done ~= nil then assert(op.done) end
    return result, failure, op
end
local function message(err)
    if not err then return nil end
    return err.kind .. " " .. err.message
end

local function client(wrapper, provider, work, fixture, env, extra)
    local config = {
        binary = work .. "/" .. fixture, cwd = work, timeout_ms = 3000,
        close_timeout_ms = 500, kill_grace_ms = 50, clear_env = true,
        env = {FAKE_PROVIDER = provider},
    }
    for key, value in pairs(env or {}) do config.env[key] = value end
    for key, value in pairs(extra or {}) do config[key] = value end
    local client, failure = wrapper.new(config)
    assert(client, failure and failure.message)
    return client
end

local function scope(ctx, python, work, stats, body)
    local peers = {
        [work .. "/fake-cli.py"] = true,
        [work .. "/fake-resident.py"] = true,
        [work .. "/interrupt-peer.py"] = true,
    }
    return wrapperHost.scope(ctx, {
        cwd = work,
        spawn = function(ownerScope, binary, args, options)
            assert(peers[binary] and options.cwd == work, "only pinned synthetic peers are allowed")
            local argv = {python, "-B", binary}
            for _, argument in ipairs(args) do table.insert(argv, argument) end
            local child = ctx.process.spawn(ownerScope.resource_owner(), argv, options)
            stats.spawned += 1
            stats.termSentAt[child.pid] = nil
            local observed = table.clone(child)
            observed.try_wait = function()
                local status = child.try_wait()
                if status then stats.reaped += 1 end
                return status
            end
            observed.try_write = function(data, offset)
                local written = child.try_write(data, offset)
                if written == 0 then stats.writable_retries += 1 end
                return written
            end
            observed.signal = function(signal)
                local sent = child.signal(signal)
                if sent and signal == "TERM" then
                    stats.termSentAt[child.pid] = ctx.task.now()
                end
                return sent
            end
            return observed
        end,
    }, body)
end

return {await = await, settle = settle, message = message, client = client, scope = scope}
