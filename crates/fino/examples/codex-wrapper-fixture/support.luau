--!nonstrict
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

return {await = await, settle = settle, message = message, client = client}
