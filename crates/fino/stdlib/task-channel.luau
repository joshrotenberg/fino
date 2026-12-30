--!strict
-- The channel that `@fino/task` exports as `task.channel`.
local types = require("@fino/task-types")

-- One value that no waiting task took. Values stay in the order they were sent.
type Item<T> = {value: T, order: number, after: Item<T>?}

-- One `next` that waits. `scope.wait` takes it in place of a duration and
-- fills in `task` and `wakes`. See `CHANNEL` in `task.luau`.
type Waiter<T> = {
    channel: true,
    timeout: number?,
    -- When `timeout` ends, once the wait has begun.
    deadline: number?,
    accept: ((T) -> boolean)?,
    -- Set when a value ends the wait, or a filter that failed for it.
    outcome: ("value" | "failed" | "cancelled")?,
    result: any,
    order: number,
    before: Waiter<T>?,
    after: Waiter<T>?,
    task: any,
    -- The scope's list of waiters that can continue. Absent when the scope was
    -- cancelled before the wait began.
    wakes: any,
}

local function open<T>(scope: types.Scope): types.Channel<T>
    if type(scope) ~= "table" or type(scope.wait) ~= "function" then
        error("task.channel: the first argument must be the scope from task.scope", 2)
    end
    local items: Item<T>? = nil
    local newest: Item<T>? = nil
    local oldestWaiter: Waiter<T>? = nil
    local newestWaiter: Waiter<T>? = nil
    local sent = 0
    local closed = false
    -- Counts the values that came back from cancelled tasks.
    local returned = 0
    -- The filter that runs, or one that has ended.
    local filter: thread? = nil

    local function guard()
        if filter ~= nil and (coroutine.status(filter) == "running" or coroutine.status(filter) == "normal") then
            error("the accept function of channel.next cannot use the same channel", 3)
        end
    end

    -- Whether `accept` takes a value. It runs in a coroutine of its own, which
    -- cannot wait, so no other task runs before the answer.
    local function takes(accept: (T) -> boolean, value: T): (boolean, any)
        local worker = coroutine.create(accept)
        local outer = filter
        filter = worker
        local ok, answer = coroutine.resume(worker, value)
        filter = outer
        if ok and coroutine.status(worker) ~= "dead" then
            coroutine.close(worker)
            return false, "the accept function of channel.next cannot wait"
        end
        return ok, answer
    end

    local function remove(waiter: Waiter<T>)
        local before, after = waiter.before, waiter.after
        if before ~= nil then
            before.after = after
        else
            oldestWaiter = after
        end
        if after ~= nil then
            after.before = before
        else
            newestWaiter = before
        end
    end

    -- End a wait. A deadline can strike at any call and turn of a loop, also
    -- in the task that sends. This has neither, so it happens whole or not.
    local function finish(waiter: Waiter<T>, outcome: "value" | "failed", result: any, order: number)
        local before, after = waiter.before, waiter.after
        if before ~= nil then
            before.after = after
        else
            oldestWaiter = after
        end
        if after ~= nil then
            after.before = before
        else
            newestWaiter = before
        end
        waiter.outcome = outcome
        waiter.result = result
        waiter.order = order
        local wakes = waiter.wakes
        local count = wakes.count + 1
        wakes[count] = waiter
        wakes.count = count
    end

    -- Give a value to the task that has waited longest and takes it, or keep it.
    local function deliver(value: T, order: number)
        -- After `close` this is a value that a cancelled task gives back. The
        -- waits have ended by then.
        local waiter = if closed then nil else oldestWaiter
        while waiter ~= nil do
            local accept = waiter.accept
            local ok, answer = true, true :: any
            if waiter.wakes == nil or waiter.wakes.over then
                -- Its scope was cancelled or has ended.
                remove(waiter)
                answer = false
            elseif accept ~= nil then
                ok, answer = takes(accept, value)
            end
            -- The filter can cancel tasks, also the one that waits with it.
            -- A removed waiter still leads to the ones behind it.
            if waiter.outcome == nil and not ok then
                finish(waiter, "failed", value, order)
            elseif waiter.outcome == nil and answer then
                finish(waiter, "value", value, order)
                return
            end
            waiter = waiter.after
        end
        local item: Item<T> = {value = value, order = order, after = nil}
        if newest == nil then
            items, newest = item, item
        elseif newest.order < order then
            newest.after = item
            newest = item
        else
            -- A cancelled task gave this value back. It goes where it was.
            local before: Item<T>? = nil
            local after = items
            while after ~= nil and after.order < order do
                before, after = after, after.after
            end
            item.after = after
            if before == nil then
                items = item
            else
                before.after = item
            end
            returned += 1
        end
    end

    local function send(value: T)
        guard()
        if value == nil then
            error("a channel cannot carry nil", 2)
        elseif closed then
            error("channel is closed", 2)
        end
        sent += 1
        deliver(value :: T, sent)
    end

    -- The oldest value that `accept` takes, after taking it out.
    local function take(accept: ((T) -> boolean)?): T?
        local item = items
        local seen = returned
        while item ~= nil do
            local ok, answer = true, true :: any
            if accept ~= nil then
                ok, answer = takes(accept, item.value)
                if not ok then
                    error(answer, 0)
                end
            end
            if answer then
                -- Look again for the one before it. A filter that cancels a
                -- task can give a value back.
                local before: Item<T>? = nil
                local other = items
                while other ~= nil and other ~= item do
                    before, other = other, other.after
                end
                if before == nil then
                    items = item.after
                else
                    before.after = item.after
                end
                if item == newest then
                    newest = before
                end
                return item.value
            end
            item = item.after
            if returned ~= seen then
                -- The value that came back can be one that this loop has passed.
                seen = returned
                item = items
            end
        end
        return nil
    end

    local function next(timeout: number?, accept: ((T) -> boolean)?): (T?, ("timeout" | "closed")?)
        guard()
        if timeout ~= nil and not (type(timeout) == "number" and timeout >= 0 and timeout < math.huge) then
            error("channel timeout must be a finite, non-negative number of seconds", 2)
        elseif accept ~= nil and type(accept) ~= "function" then
            error("the second argument of channel.next must be a function", 2)
        end
        local deadline: number? = nil
        while true do
            local value = take(accept)
            if value ~= nil then
                return value, nil
            elseif closed then
                return nil, "closed"
            elseif timeout == 0 then
                return nil, "timeout"
            elseif not coroutine.isyieldable() then
                error("channel.next cannot wait here; call it from a task of the scope, not from a callback or inside task.with_timeout", 2)
            end

            local behind = newestWaiter
            local waiter: Waiter<T> = {
                channel = true,
                timeout = timeout,
                deadline = deadline,
                accept = accept,
                outcome = nil,
                result = nil,
                order = 0,
                before = behind,
                after = nil,
                task = nil,
                wakes = nil,
            }
            if behind == nil then
                oldestWaiter = waiter
            else
                behind.after = waiter
            end
            newestWaiter = waiter
            -- The scope refuses a caller that is not one of its tasks.
            local waited = pcall(scope.wait :: any, waiter, function()
                -- The task was cancelled.
                if waiter.outcome == nil then
                    remove(waiter)
                elseif waiter.outcome == "value" then
                    deliver(waiter.result, waiter.order)
                end
                waiter.outcome = "cancelled"
            end)
            if waiter.outcome == "value" then
                return waiter.result, nil
            elseif waiter.outcome == nil then
                remove(waiter)
                if not waited then
                    error("channel.next can only wait in a task of the scope that the channel was made with, and not in an accept function", 2)
                end
                return nil, if closed then "closed" else "timeout"
            end
            -- The filter failed in the task that sent. Its error belongs here,
            -- but a deadline of the sender does not. Asking again tells which.
            if accept ~= nil then
                local ok, problem = takes(accept, waiter.result)
                if not ok then
                    error(problem, 0)
                end
            end
            deadline = waiter.deadline
        end
    end

    return table.freeze({
        send = send,
        next = next,
        close = function()
            guard()
            -- No call and no loop from here, as in `finish`.
            closed = true
            local wakes = if oldestWaiter ~= nil then oldestWaiter.wakes else nil
            if wakes ~= nil then
                local count = wakes.count + 1
                wakes[count] = {closing = oldestWaiter}
                wakes.count = count
            end
        end,
    })
end

return {open = open}
