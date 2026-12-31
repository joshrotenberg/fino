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

-- One call of `next` that waits. It keeps its place in the list until it gets a
-- value or gives up.
type Waiter<T> = {
    accept: ((T) -> boolean)?,
    -- The value that ends the wait.
    item: Item<T>?,
    -- The value for which `accept` failed.
    failed: Item<T>?,
    -- Whether `accept` failed in the waiter's own task, and with what.
    raises: boolean,
    problem: any,
    before: Waiter<T>?,
    after: Waiter<T>?,
    -- Whether it has left the list.
    gone: boolean,
    -- The scheduler reads and writes the rest. The first two name the wait.
    slot: number,
    order: number,
    deadline: number | false,
    list: Waiters<T>,
    -- Whether something else than the time ended the wait.
    roused: boolean,
}

type Waiters<T> = {
    first: Waiter<T>?,
    last: Waiter<T>?,
    -- Whether a task was cancelled that may have held a value. The scheduler
    -- sets this as it cancels the task, and wakes the first waiter.
    freed: boolean,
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
    local waiters: Waiters<T> = {first = nil, last = nil, freed = false}
    local closed = false
    -- Whether `settle` has begun and not finished.
    local unsettled = false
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
    -- return whether it could. `fresh` puts the item on the list. Everything
    -- after the first call is whole.
    local function finish(waiter: Waiter<T>, item: Item<T>, failed: boolean, fresh: boolean): boolean
        if waiter.roused then
            if not waits(waiter.slot, waiter.order) then
                return false
            end
        else
            local order = rouse(waiter.slot, waiter.order)
            if order == nil then
                return false
            end
            waiter.order = order
            waiter.roused = true
        end
        if failed then
            waiter.failed = item
            return true
        end
        waiter.item = item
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
        item.holder = waiter
        if fresh then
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

    local settle: (me: Waiter<T>?) -> ()

    -- Give an item to the task that has waited longest and takes it. `me` is the
    -- waiter of the task that runs, if it is on the list. An item that is not
    -- fresh goes to nobody once a filter has cancelled a task: `settle` starts
    -- again.
    local function offer(item: Item<T>, fresh: boolean, me: Waiter<T>?): boolean
        local waiter = waiters.first
        while waiter ~= nil do
            if me ~= nil and waiter == me then
                if me.item == nil and not me.raises then
                    local accept = me.accept
                    local ok, answer = true, true :: any
                    if accept ~= nil then
                        ok, answer = takes(accept, item.value)
                    end
                    if waiters.freed then
                        return false
                    elseif not ok then
                        -- The others come first.
                        me.raises = true
                        me.problem = answer
                    elseif answer then
                        me.item = item
                        return true
                    end
                end
            elseif not waits(waiter.slot, waiter.order) then
                leave(waiter)
            elseif waiter.failed == nil then
                local accept = waiter.accept
                local ok, answer = true, true :: any
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                end
                if waiters.freed then
                    -- The filter cancelled a task, whose value may be older.
                    if not fresh then
                        return false
                    end
                    settle(me)
                    waiter = waiters.first
                    continue
                elseif (not ok or answer) and finish(waiter, item, not ok, fresh) and ok then
                    return true
                end
            end
            waiter = waiter.after
        end
        return false
    end

    -- Whether no task is about to receive the item.
    local function free(item: Item<T>): boolean
        local holder = item.holder
        return holder == nil or not waits(holder.slot, holder.order)
    end

    -- Hand out what cancelled tasks held, before anything else happens to the
    -- channel. If an interrupt ends this, the next call starts again. So does
    -- the walk when a filter cancels another task that held a value.
    function settle(me: Waiter<T>?)
        while waiters.freed or unsettled do
            unsettled = true
            waiters.freed = false
            local item = items.first
            while item ~= nil and not waiters.freed do
                if item.holder ~= nil and not (me ~= nil and item == me.item) and free(item) then
                    if not offer(item, false, me) and not waiters.freed then
                        item.holder = nil
                    end
                end
                item = item.after
            end
            if not waiters.freed then
                unsettled = false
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
        settle(nil)
        local item: Item<T> = {value = value :: T, holder = nil, before = nil, after = nil}
        if not offer(item, true, nil) then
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

    -- The oldest item that no task holds and `accept` takes. Raises what
    -- `accept` raises.
    local function find(accept: ((T) -> boolean)?, me: Waiter<T>?): Item<T>?
        settle(me)
        local item = items.first
        while true do
            if me ~= nil and me.raises then
                leave(me)
                error(me.problem, 0)
            elseif me ~= nil and me.item ~= nil then
                return me.item
            elseif item == nil then
                return nil
            end
            local ok, answer = true, false :: any
            if free(item) then
                answer = true
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                end
            end
            if not ok then
                if me ~= nil then
                    me.raises = true
                end
                settle(me)
                if me ~= nil then
                    leave(me)
                end
                error(answer, 0)
            elseif waiters.freed then
                -- The filter cancelled a task that held a value.
                settle(me)
                item = items.first
            elseif answer then
                return item
            else
                item = item.after
            end
        end
    end

    local function next(timeout: number?, accept: ((T) -> boolean)?): (T?, ("timeout" | "closed")?)
        guard()
        if timeout ~= nil and not (type(timeout) == "number" and timeout >= 0 and timeout < math.huge) then
            error("channel timeout must be a finite, non-negative number of seconds", 2)
        elseif accept ~= nil and type(accept) ~= "function" then
            error("the second argument of channel.next must be a function", 2)
        end
        local item = find(accept, nil)
        if item ~= nil then
            remove(item)
            return item.value, nil
        elseif closed then
            return nil, "closed"
        elseif timeout == 0 then
            return nil, "timeout"
        elseif not coroutine.isyieldable() then
            error("channel.next cannot wait here; call it from a task of the scope, not from a callback or inside task.with_timeout", 2)
        end

        local last = waiters.last
        local waiter: Waiter<T> = {
            accept = accept,
            item = nil,
            failed = nil,
            raises = false,
            problem = nil,
            before = last,
            after = nil,
            gone = false,
            slot = 0,
            order = 0,
            deadline = false,
            list = waiters,
            roused = false,
        }
        if last == nil then
            waiters.first = waiter
        else
            last.after = waiter
        end
        waiters.last = waiter
        while true do
            local waited, problem = pcall(listen :: any, waiter, timeout, function()
                -- The task was cancelled.
                leave(waiter)
            end)
            local received = waiter.item
            if received ~= nil then
                -- This task may have been awake to hand out others.
                settle(waiter)
                remove(received)
                return received.value, nil
            elseif not waited then
                leave(waiter)
                if type(problem) == "string" and string.find(problem, "requires a task owned by this scope", 1, true) then
                    error("channel.next can only wait in a task of the scope that the channel was made with, and not in an accept function", 2)
                end
                error(problem, 0)
            end
            -- The time is up, the channel is closed, this task has to hand out
            -- a value, or its filter failed in the task that sent. In the last
            -- case the error belongs here, but a deadline of that task does
            -- not. Asking again tells which it was.
            local failed = waiter.failed
            if failed ~= nil and accept ~= nil then
                local ok, failure = takes(accept, failed.value)
                if not ok then
                    waiter.raises = true
                    waiter.problem = failure
                end
            end
            item = find(accept, waiter)
            if item ~= nil or closed or not waiter.roused then
                leave(waiter)
                if item ~= nil then
                    remove(item)
                    return item.value, nil
                end
                return nil, if closed then "closed" else "timeout"
            end
            waiter.failed = nil
            waiter.roused = false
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
