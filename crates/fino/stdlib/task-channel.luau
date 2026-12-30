--!strict
-- The channel that `@fino/task` exports as `task.channel`.
--
-- A deadline or Ctrl-C can strike at any call, return and turn of a loop, also
-- in the task that sends or cancels. What must happen whole is written without
-- any of these, and is marked "whole".
local types = require("@fino/task-types")

-- The state in `task.luau` of a task that was cancelled or never got to wait.
local IDLE = 0

-- A value stays in the list until its receiver runs, so a receiver that is
-- cancelled first cannot lose it.
type Item<T> = {
    value: T,
    -- The waiting task that gets this value.
    holder: Waiter<T>?,
    before: Item<T>?,
    after: Item<T>?,
}

-- One `next` that waits. `scope.wait` takes it in place of a duration and
-- fills in `task`, `wakes` and `deadline`. See `CHANNEL` in `task.luau`.
type Waiter<T> = {
    channel: true,
    timeout: number?,
    -- When `timeout` ends, once the wait has begun.
    deadline: number?,
    accept: ((T) -> boolean)?,
    -- The value that ends the wait.
    item: Item<T>?,
    -- The value for which `accept` failed.
    failed: Item<T>?,
    before: Waiter<T>?,
    after: Waiter<T>?,
    task: any,
    -- The scope's list of waiters that can continue.
    wakes: any,
}

local function dead(waiter: Waiter<any>): boolean
    return waiter.task == nil or waiter.task.state == IDLE or waiter.wakes.over
end

local function open<T>(scope: types.Scope): types.Channel<T>
    if type(scope) ~= "table" or type(scope.wait) ~= "function" then
        error("task.channel: the first argument must be the scope from task.scope", 2)
    end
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

    -- Take an item or a waiter off its list. Whole. The node still leads to
    -- the one behind it, for a loop that has reached it.
    local function unlink(list: any, node: any)
        local before, after = node.before, node.after
        if before ~= nil then
            before.after = after
        else
            list.first = after
        end
        if after ~= nil then
            after.before = before
        else
            list.last = before
        end
    end

    -- Let a waiter continue, with `item` or because its filter failed for it.
    -- `fresh` puts the item on the list. Whole.
    local function finish(waiter: Waiter<T>, item: Item<T>, failed: boolean, fresh: boolean)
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
        end
        local wakes = waiter.wakes
        local count = wakes.count + 1
        wakes[count] = waiter
        wakes.count = count
    end

    -- Give an item to the task that has waited longest and takes it.
    local function offer(item: Item<T>, fresh: boolean): boolean
        local waiter = waiters.first
        while waiter ~= nil do
            if dead(waiter) then
                unlink(waiters, waiter)
            else
                local accept = waiter.accept
                local ok, answer = true, true :: any
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                end
                -- The filter can cancel tasks, also the one that waits with it.
                if not dead(waiter) and (not ok or answer) then
                    finish(waiter, item, not ok, fresh)
                    if ok then
                        return true
                    end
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
        if not offer(item, true) then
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
            if item.holder == nil or dead(item.holder) then
                local ok, answer = true, true :: any
                if accept ~= nil then
                    ok, answer = takes(accept, item.value)
                    if not ok then
                        error(answer, 0)
                    end
                end
                -- The filter can cancel a task, and its value then goes to
                -- the next one that waits, or is one that this loop has passed.
                if answer and (item.holder == nil or dead(item.holder)) then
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
        local deadline: number? = nil
        while true do
            local item = find(accept)
            if item ~= nil then
                unlink(items, item)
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
                channel = true,
                timeout = timeout,
                deadline = deadline,
                accept = accept,
                item = nil,
                failed = nil,
                before = last,
                after = nil,
                task = nil,
                wakes = nil,
            }
            if last == nil then
                waiters.first = waiter
            else
                last.after = waiter
            end
            waiters.last = waiter
            local waited, problem = pcall(scope.wait :: any, waiter, function()
                -- The task was cancelled.
                local held = waiter.item
                if held == nil then
                    if waiter.failed == nil then
                        unlink(waiters, waiter)
                    end
                else
                    freed += 1
                    if closed or not offer(held, false) then
                        held.holder = nil
                    end
                end
            end)
            local received = waiter.item
            if received ~= nil then
                unlink(items, received)
                return received.value, nil
            elseif waiter.failed == nil then
                unlink(waiters, waiter)
                if not waited then
                    if type(problem) == "string" and string.find(problem, "requires a task owned by this scope", 1, true) then
                        error("channel.next can only wait in a task of the scope that the channel was made with, and not in an accept function", 2)
                    end
                    error(problem, 0)
                end
                return nil, if closed then "closed" else "timeout"
            elseif accept ~= nil then
                -- The filter failed in the task that sent. Its error belongs
                -- here, but a deadline of the sender does not. Asking again
                -- tells which it was.
                local ok, failure = takes(accept, waiter.failed.value)
                if not ok then
                    error(failure, 0)
                end
            end
            deadline = waiter.deadline
        end
    end

    local function finishAll()
        -- A task that never got to wait has no `wakes`.
        local waiter = waiters.first
        while waiter ~= nil and waiter.wakes == nil do
            waiter = waiter.after
        end
        -- Whole.
        closed = true
        if waiter ~= nil then
            local wakes = waiter.wakes
            local count = wakes.count + 1
            wakes[count] = {closing = waiter}
            wakes.count = count
        end
    end

    return table.freeze({
        send = send,
        next = next,
        close = function()
            guard()
            finishAll()
        end,
    })
end

return {open = open}
