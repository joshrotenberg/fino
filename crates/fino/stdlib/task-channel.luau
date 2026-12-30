--!strict
-- The channel that `@fino/task` exports as `task.channel`.
local types = require("@fino/task-types")

-- One value that no waiting task took. Values stay in the order they were sent.
type Item<T> = {value: T, order: number, after: Item<T>?}

-- One `next` that waits. `scope.wait` takes it in place of a duration and
-- fills in `task` and `wake`. See `CHANNEL` in `task.luau`.
type Waiter<T> = {
    channel: true,
    timeout: number?,
    accept: ((T) -> boolean)?,
    -- Set when `send`, `close` or a filter that failed ends the wait.
    outcome: ("value" | "closed" | "failed")?,
    result: any,
    order: number,
    before: Waiter<T>?,
    after: Waiter<T>?,
    task: any,
    wake: ((task: any) -> ())?,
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
    local filtering = false

    local function guard()
        if filtering then
            error("the accept function of channel.next cannot use the same channel", 3)
        end
    end

    -- Whether `accept` takes a value. It runs in a coroutine of its own, which
    -- cannot wait, so no other task runs before the answer.
    local function takes(accept: (T) -> boolean, value: T): (boolean, any)
        local worker = coroutine.create(accept)
        local outer = filtering
        filtering = true
        local ok, answer = coroutine.resume(worker, value)
        filtering = outer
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

    local function finish(waiter: Waiter<T>, outcome: "value" | "closed" | "failed", result: any)
        remove(waiter)
        waiter.outcome = outcome
        waiter.result = result
        assert(waiter.wake)(waiter.task)
    end

    -- Give a value to the task that has waited longest and takes it, or keep it.
    local function deliver(value: T, order: number)
        local waiter = oldestWaiter
        while waiter ~= nil do
            local accept = waiter.accept
            local ok, answer = true, true :: any
            if accept ~= nil then
                ok, answer = takes(accept, value)
            end
            -- The filter can cancel tasks, also the one that waits with it.
            -- A removed waiter still leads to the ones behind it.
            if waiter.outcome == nil and (not ok or answer) then
                waiter.order = order
                finish(waiter, if ok then "value" else "failed", if ok then value else answer)
                if ok then
                    return
                end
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

    local function next(timeout: number?, accept: ((T) -> boolean)?): (T?, ("timeout" | "closed")?)
        guard()
        if timeout ~= nil and not (type(timeout) == "number" and timeout >= 0 and timeout < math.huge) then
            error("channel timeout must be a finite, non-negative number of seconds", 2)
        elseif accept ~= nil and type(accept) ~= "function" then
            error("the second argument of channel.next must be a function", 2)
        end
        local item = items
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
                return item.value, nil
            end
            item = item.after
        end
        if closed then
            return nil, "closed"
        elseif timeout == 0 then
            return nil, "timeout"
        elseif not coroutine.isyieldable() then
            error("channel.next cannot wait inside task.with_timeout; pass it a timeout instead", 2)
        end

        local waiter: Waiter<T> = {
            channel = true,
            timeout = timeout,
            accept = accept,
            outcome = nil,
            result = nil,
            order = 0,
            before = newestWaiter,
            after = nil,
            task = nil,
            wake = nil,
        }
        if newestWaiter == nil then
            oldestWaiter = waiter
        else
            newestWaiter.after = waiter
        end
        newestWaiter = waiter
        -- The scope refuses a caller that is not one of its tasks.
        local waited = pcall(scope.wait :: any, waiter, function()
            -- The task was cancelled.
            if waiter.outcome == nil then
                waiter.outcome = "closed"
                remove(waiter)
            elseif waiter.outcome == "value" then
                deliver(waiter.result, waiter.order)
            end
        end)
        local outcome = waiter.outcome
        if outcome == "value" then
            return waiter.result, nil
        elseif outcome == "closed" then
            return nil, "closed"
        elseif outcome == "failed" then
            error(waiter.result, 0)
        end
        remove(waiter)
        if not waited then
            error("channel.next can only wait in a task of the scope that the channel was made with", 2)
        end
        return nil, "timeout"
    end

    return table.freeze({
        send = send,
        next = next,
        close = function()
            guard()
            closed = true
            local waiter = oldestWaiter
            while waiter ~= nil do
                finish(waiter, "closed", nil)
                waiter = waiter.after
            end
        end,
    })
end

return {open = open}
