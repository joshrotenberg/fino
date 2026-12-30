--!strict
local types = require("@fino/task-types")
local check = require("@fino/context-check").check

type Callback = () -> ()
export type Handle = types.Handle
export type Scope = types.Scope
export type Context = types.Context
export type Status = types.Status

type Scheduled = {
    worker: thread,
    deadline: number,
    order: number,
    started: number?,
}

local WAIT = {}
local activeScopes: {[thread]: Scope?} = {}

local function validateDuration(seconds: number)
    assert(seconds >= 0 and seconds < math.huge, "task duration must be finite and non-negative")
end

local function driveScope(ctx: types.Context, body: (Scope) -> (), owner: unknown): Status
    local scope: Scope
    local clock = ctx.task
    local live: {[thread]: boolean} = {}
    local pending: {[thread]: Scheduled} = {}
    local order = 0
    local cancelled = false
    local closed = false
    local lastTime = 0

    local function readClock(): number
        local now = clock.now()
        assert(type(now) == "number" and now >= lastTime and now < math.huge,
            "task clock must return finite, non-decreasing seconds")
        lastTime = now
        return now
    end

    local function checkOpen()
        assert(not cancelled and not closed, "task scope is closed")
    end

    local function schedule(worker: thread, deadline: number, started: number?)
        assert(deadline < math.huge, "task deadline exceeds the clock range")
        order += 1
        pending[worker] = {worker = worker, deadline = deadline, order = order, started = started}
    end

    local function resume(worker: thread, elapsed: number?, driver: boolean)
        activeScopes[worker] = scope
        local ok, yielded, seconds = coroutine.resume(worker, elapsed)
        activeScopes[worker] = nil
        if not ok then
            live[worker] = nil
            -- Preserve host error values, including the typed interrupt.
            if driver and type(yielded) == "string" then
                -- In the form that `src/errors.rs` removes when a script catches the error.
                local frames = string.gsub(debug.traceback(worker), "[^\n]+", "\t%0")
                frames = string.gsub(frames, "\n+$", "")
                error(`{yielded}\nstack traceback:\n{frames}`, 0)
            end
            error(yielded, 0)
        end
        if coroutine.status(worker) == "dead" then
            live[worker] = nil
        elseif not cancelled then
            if yielded ~= WAIT or type(seconds) ~= "number" then
                live[worker] = nil
                coroutine.close(worker)
                error("scheduled tasks must yield through scope.wait", 0)
            end
            local start = readClock()
            schedule(worker, start + seconds, start)
        end
    end

    local function makeTask(callback: Callback): (thread, Handle)
        checkOpen()
        local worker = coroutine.create(callback)
        live[worker] = true
        local handle: Handle = table.freeze({
            cancel = function(): boolean
                if pending[worker] == nil then
                    return false
                end
                pending[worker] = nil
                live[worker] = nil
                coroutine.close(worker)
                return true
            end,
        })
        return worker, handle
    end

    local function spawn(callback: Callback): Handle
        local worker, handle = makeTask(callback)
        resume(worker, nil, false)
        return handle
    end

    local function delay(seconds: number, callback: Callback): Handle
        validateDuration(seconds)
        local worker, handle = makeTask(callback)
        schedule(worker, readClock() + seconds, nil)
        return handle
    end

    local function wait(seconds: number?): number
        assert(live[coroutine.running()], "scope.wait requires a task owned by this scope")
        assert(coroutine.isyieldable(), "scope.wait needs a yieldable callback; put task.with_timeout around task.scope")
        local duration = seconds or 0
        validateDuration(duration)
        return coroutine.yield(WAIT, duration)
    end

    scope = table.freeze({
        spawn = spawn,
        defer = function(callback)
            return delay(0, callback)
        end,
        delay = delay,
        wait = wait,
        cancel = function(): boolean
            if cancelled or closed then
                return false
            end
            cancelled = true
            return true
        end,
        resource_owner = function(): unknown
            checkOpen()
            assert(live[coroutine.running()], "scope resources require a task owned by this scope")
            assert(owner ~= nil, "task scope has no host resource owner")
            return owner
        end,
    })

    local function drive()
        local root = coroutine.create(function()
            body(scope)
        end)
        live[root] = true
        resume(root, nil, true)
        while not cancelled do
            local first: Scheduled? = nil
            for _, job in pending do
                if first == nil or job.deadline < first.deadline
                    or (job.deadline == first.deadline and job.order < first.order) then
                    first = job
                end
            end
            local job = first
            if job == nil then
                break
            end
            local worker = job.worker
            local now = readClock()
            if now < job.deadline then
                clock.wait_until(job.deadline)
                now = readClock()
            end
            -- The host can cancel the scope or the selected task while waiting.
            if not cancelled and pending[worker] == job then
                assert(now >= job.deadline, "task clock returned before the deadline")
                pending[worker] = nil
                local started = job.started
                resume(worker, if started ~= nil then now - started else nil, true)
            end
        end
    end

    local ok, failure = pcall(drive)
    closed = true
    for worker in live do
        if coroutine.status(worker) == "suspended" then
            coroutine.close(worker)
        end
    end
    table.clear(live)
    table.clear(pending)
    if not ok then
        error(failure, 0)
    end
    return if cancelled then "cancelled" else "completed"
end

local function runScope(ctx: types.Context, body: (Scope) -> ()): Status
    check(ctx, "task", "task.scope")
    local withResources = ctx.task.with_resources
    if withResources == nil then
        return driveScope(ctx, body, nil)
    end
    return withResources(function(owner)
        return driveScope(ctx, body, owner)
    end)
end

local function withTimeout<R...>(ctx: types.Context, seconds: number, body: () -> (R...)): (R...)
    check(ctx, "task", "task.with_timeout")
    local run = assert(ctx.task.with_timeout, "task host does not support operation deadlines")
    return run(seconds, body)
end

local function currentScope(): Scope?
    return activeScopes[coroutine.running()]
end

return table.freeze({scope = runScope, with_timeout = withTimeout, current_scope = currentScope})
