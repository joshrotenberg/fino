--!strict
-- The channel that `@fino/task` exports as `task.channel`.
local types = require("@fino/task-types")

local function open<T>(scope: types.Scope): types.Channel<T>
    -- A host event that wakes every waiting task. A clock without host events
    -- repeats the look every 5 ms instead. See `Clock.events`.
    local changed = (scope.resource_owner() :: any):signal()
    -- Values keep the number they arrived with, so a task that is woken looks
    -- only at what it has not refused. A value that was taken leaves a gap.
    local values: {[number]: T} = {}
    local first = 1
    local last = 0
    local closed = false

    local function send(value: T)
        if value == nil then
            error("a channel cannot carry nil", 2)
        elseif closed then
            error("channel is closed", 2)
        end
        last += 1
        values[last] = value
        changed:wake()
    end

    local function next(timeout: number?, accept: ((T) -> boolean)?): (T?, ("timeout" | "closed")?)
        if timeout ~= nil and not (timeout >= 0 and timeout < math.huge) then
            error("channel timeout must be finite and non-negative", 2)
        end
        local expired = timeout == 0
        local timer: types.Handle? = nil
        local function stop()
            if timer ~= nil then
                timer.cancel()
            end
        end
        local index = first
        while true do
            while index <= last do
                local value = values[index]
                if value ~= nil then
                    local ok, taken = true, true
                    if accept ~= nil then
                        ok, taken = pcall(accept, value)
                        if not ok then
                            stop()
                            error(taken, 0)
                        end
                    end
                    -- Another task can take the value while `accept` waits.
                    if taken and values[index] ~= nil then
                        values[index] = nil
                        while first <= last and values[first] == nil do
                            first += 1
                        end
                        stop()
                        return value, nil
                    end
                end
                index += 1
            end
            if closed then
                stop()
                return nil, "closed"
            elseif expired then
                return nil, "timeout"
            end
            -- Raises for a caller that cannot wait here, before a timer exists
            -- that would keep the scope open.
            scope.resource_owner()
            if timeout ~= nil and timer == nil and coroutine.isyieldable() then
                timer = scope.delay(timeout, function()
                    expired = true
                    changed:wake()
                end)
            end
            (scope.wait :: any)(changed, stop)
        end
    end

    return table.freeze({
        send = send,
        next = next,
        close = function()
            closed = true
            changed:wake()
        end,
    })
end

return {open = open}
