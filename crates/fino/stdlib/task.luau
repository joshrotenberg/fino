--!strict
local types = require("@fino/task-types")

type Callback = () -> ()
export type Handle = {read cancel: () -> boolean}
export type Scope = {
    read spawn: (Callback) -> Handle,
    read defer: (Callback) -> Handle,
    read delay: (seconds: number, Callback) -> Handle,
    read wait: (seconds: number?) -> number,
    read cancel: () -> boolean,
}
export type Status = "completed" | "cancelled"

type Scheduled = {
    worker: thread,
    deadline: number,
    order: number,
    started: number?,
}

local WAIT = {}

local function validateDuration(seconds: number)
    assert(seconds >= 0 and seconds < math.huge, "task duration must be finite and non-negative")
end

local function runScope(ctx: types.Context, body: (Scope) -> ()): Status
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
        local ok, yielded, seconds = coroutine.resume(worker, elapsed)
        if not ok then
            live[worker] = nil
            -- Preserve host error values, including the typed interrupt.
            local cause = if driver and type(yielded) == "string" then debug.traceback(worker, yielded) else yielded
            error(cause, 0)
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
        local duration = seconds or 0
        validateDuration(duration)
        return coroutine.yield(WAIT, duration)
    end

    local scope: Scope = table.freeze({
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

return table.freeze({scope = runScope})
