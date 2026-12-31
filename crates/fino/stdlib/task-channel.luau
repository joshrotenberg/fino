--!strict
-- The channel that `@fino/task` exports as `task.channel`.
--
-- A deadline or Ctrl-C can strike at any call, return and turn of a loop, also
-- in the task that sends or cancels. What must happen whole is written without
-- any of these, and is marked "whole".
local core = require("@fino/task-core")
local types = require("@fino/task-types")

-- A value stays in the list until its receiver runs, so a receiver that is
-- cancelled first cannot lose it.
type Item<T> = {
    value: T,
    -- The waiting task that gets this value.
    holder: Waiter<T>?,
    before: Item<T>?,
    after: Item<T>?,
}

-- One `next` that waits.
type Waiter<T> = {
    accept: ((T) -> boolean)?,
    -- The value that ends the wait.
    item: Item<T>?,
    -- The value for which `accept` failed.
    failed: Item<T>?,
    before: Waiter<T>?,
    after: Waiter<T>?,
    -- Whether it has left the list.
    gone: boolean,
    -- The channel's list, for the scheduler: when it cancels a task that is
    -- about to receive a value, it ends the waits on the list, and each task
    -- looks for the value itself. No Luau runs in between.
    list: {first: Waiter<T>?, last: Waiter<T>?},
    -- Whether the wait ended that way, or by `close`.
    roused: boolean,
    -- Where its task waits. The scheduler fills them in.
    slot: number,
    order: number,
}

-- `task.channel` calls this, so level 3 is the script.
local function open<T>(listeners: core.Listeners, scope: types.Scope): types.Channel<T>
    local listenIn, rouse, rouseAll, waits = listeners(scope)
    if listenIn == nil then
        error("task.channel: the first argument must be the scope from task.scope", 3)
    end
    local listen = listenIn
    -- Both lists are in the order of arrival.
    local items: {first: Item<T>?, last: Item<T>?} = {first = nil, last = nil}
    local waiters: {first: Waiter<T>?, last: Waiter<T>?} = {first = nil, last = nil}
    local closed = false
    -- Counts the values that cancelled tasks left.
    local freed = 0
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

    -- Take a waiter off its list. Whole. It still leads to the one behind it,
    -- for a loop that has reached it.
    local function leave(waiter: Waiter<T>)
        if waiter.gone then
            return
        end
        waiter.gone = true
        local before, after = waiter.before, waiter.after
        if before ~= nil then
            before.after = after
        else
            waiters.first = after
        end
        if after ~= nil then
            after.before = before
        else
            waiters.last = before
        end
    end

    -- Take an item off its list. Whole.
    local function remove(item: Item<T>)
        local before, after = item.before, item.after
        if before ~= nil then
            before.after = after
        else
            items.first = after
        end
        if after ~= nil then
            after.before = before
        else
            items.last = before
        end
    end

    -- Let a waiter go on, with `item` or because its filter failed for it, and
    -- return whether it still waited. Everything after `rouse` is whole.
    local function finish(waiter: Waiter<T>, item: Item<T>, failed: boolean): boolean
        local order = rouse(waiter.slot, waiter.order)
        if order == nil then
            return false
        end
        waiter.order = order
        waiter.gone = true
        local before, after = waiter.before, waiter.after
        if before ~= nil then
            before.after = after
        else
            waiters.first = after
        end
        if after ~= nil then
            after.before = before
        else
            waiters.last = before
        end
        if failed then
            waiter.failed = item
        else
            waiter.item = item
            item.holder = waiter
            local last = items.last
            item.before = last
            if last == nil then
                items.first = item
            else
                last.after = item
            end
            items.last = item
        end
        return true
    end

    -- Whether no task is about to receive the item.
    local function free(item: Item<T>): boolean
        local holder = item.holder
        return holder == nil or not waits(holder.slot, holder.order)
    end

    -- Give a new item to the task that has waited longest and takes it.
    local function offer(item: Item<T>): boolean
        local waiter = waiters.first
        while waiter ~= nil do
            if not waits(waiter.slot, waiter.order) then
                -- It was cancelled, or it is about to look for itself.
                leave(waiter)
            else
                local accept = waiter.accept
                local ok, answer = true, true :: any
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                end
                if (not ok or answer) and finish(waiter, item, not ok) and ok then
                    return true
                end
            end
            waiter = waiter.after
        end
        return false
    end

    local function send(value: T)
        guard()
        if value == nil then
            error("a channel cannot carry nil", 2)
        elseif closed then
            error("channel is closed", 2)
        end
        local item: Item<T> = {value = value :: T, holder = nil, before = nil, after = nil}
        if not offer(item) then
            -- Whole.
            local last = items.last
            item.before = last
            if last == nil then
                items.first = item
            else
                last.after = item
            end
            items.last = item
        end
    end

    -- The oldest item that no task holds and `accept` takes.
    local function find(accept: ((T) -> boolean)?): Item<T>?
        local item = items.first
        local seen = freed
        while item ~= nil do
            if free(item) then
                local ok, answer = true, true :: any
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                    if not ok then
                        error(answer, 0)
                    end
                end
                -- The filter can cancel a task, and its value then goes to
                -- the next one that waits, or is one that this loop has passed.
                if answer and free(item) then
                    return item
                end
            end
            item = item.after
            if freed ~= seen then
                seen = freed
                item = items.first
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
        -- What is left of the time.
        local left = timeout
        while true do
            local item = find(accept)
            if item ~= nil then
                remove(item)
                return item.value, nil
            elseif closed then
                return nil, "closed"
            elseif left == 0 then
                return nil, "timeout"
            elseif not coroutine.isyieldable() then
                error("channel.next cannot wait here; call it from a task of the scope, not from a callback or inside task.with_timeout", 2)
            end

            local last = waiters.last
            local waiter: Waiter<T> = {
                accept = accept,
                item = nil,
                failed = nil,
                before = last,
                after = nil,
                gone = false,
                list = waiters,
                roused = false,
                slot = 0,
                order = 0,
            }
            if last == nil then
                waiters.first = waiter
            else
                last.after = waiter
            end
            waiters.last = waiter
            local waited, elapsed = pcall(listen :: any, waiter, left, function()
                -- The task was cancelled.
                if waiter.item == nil then
                    leave(waiter)
                else
                    freed += 1
                end
            end)
            local received, failed = waiter.item, waiter.failed
            if received ~= nil then
                remove(received)
                return received.value, nil
            end
            leave(waiter)
            if not waited then
                if type(elapsed) == "string" and string.find(elapsed, "requires a task owned by this scope", 1, true) then
                    error("channel.next can only wait in a task of the scope that the channel was made with, and not in an accept function", 2)
                end
                error(elapsed, 0)
            elseif failed ~= nil and accept ~= nil then
                -- The filter failed in the task that sent. Its error belongs
                -- here, but a deadline of that task does not. Asking again
                -- tells which it was.
                local ok, failure = takes(accept, failed.value)
                if not ok then
                    error(failure, 0)
                end
            end
            if left ~= nil then
                -- One more look when the time is up.
                left = if failed ~= nil or waiter.roused then math.max(0, left - elapsed) else 0
            end
        end
    end

    return table.freeze({
        send = send,
        next = next,
        close = function()
            guard()
            rouseAll(waiters.first)
            closed = true
        end,
    })
end

return {open = open}
