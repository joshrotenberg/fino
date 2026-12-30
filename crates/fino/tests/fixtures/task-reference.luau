--!strict
-- `@fino/task` as it was before its core moved to Rust, for comparison. The
-- lines marked CHANGED differ from it. They are the points where the native
-- scheduler is meant to differ, and nothing else is.
local types = require("@fino/task-types")

type Callback = () -> ()
export type Handle = types.Handle
export type Scope = types.Scope
export type Context = types.Context
export type Status = types.Status

-- Where a task waits. A running or finished task is idle.
local IDLE = 0
local READY = 1 -- due now, in arrival order
local TIMER = 2 -- in the deadline heap
local PARKED = 3 -- waiting for a host event

-- A field that can be empty holds false, never nil. The collector retires
-- the key of a nil field, and the next write then has to rebuild the table.
type Task = {
    worker: thread,
    state: number,
    deadline: number,
    order: number,
    -- When the task began its timed wait.
    started: number | false,
    -- Heap position of a timer, or the slot of a parked task.
    index: number,
    -- The host event that parked or woke the task.
    event: any,
    -- Runs when the task is cancelled while it waits for a host event.
    abandon: (() -> ()) | false,
}

local WAIT = {}
-- `scope.wait(event)` yields this marker with a host event. See `Clock.events`.
local EVENT = {}
-- A clock without host events re-polls a waiting provider at this interval.
local EVENT_POLL = 0.005
-- A scope that always has runnable tasks still lets the host deliver events.
local EVENT_TURN = 64
local CLOCK_RANGE = "task clock must return finite, non-decreasing seconds"
local DEADLINE_RANGE = "task deadline exceeds the clock range"
local DURATION_RANGE = "task duration must be finite and non-negative"
local SCOPE_CLOSED = "task scope is closed"

-- The task that a scheduler is resuming at this moment, and the scope that
-- owns it. A resume inside a resume puts the outer pair back when it
-- returns, so the pair always describes the innermost task that is running.
local activeTask: thread? = nil
local activeScope: Scope? = nil
-- A task switch stays a handful of calls however many tasks are waiting, so
-- the scheduler's own steps are branches and upvalue calls.
local create = coroutine.create
local close = coroutine.close
local isyieldable = coroutine.isyieldable
local running = coroutine.running
local status = coroutine.status
local yield = coroutine.yield
local resumeWorker = coroutine.resume

-- CHANGED: `now` and `arm` cannot yield. Luau refuses a yield across a C
-- function without a continuation, such as `gsub`.
local function unyielding(callback: any, ...: any): any
    local arguments = table.pack(...)
    local result: any
    string.gsub("x", "x", function()
        result = callback(table.unpack(arguments, 1, arguments.n))
        return ""
    end)
    return result
end

local function before(left: Task, right: Task): boolean
    return left.deadline < right.deadline or (left.deadline == right.deadline and left.order < right.order)
end

local function driveScope(ctx: types.Context, body: (Scope) -> (), owner: unknown): Status
    local scope: Scope
    local clock = ctx.task
    local events: types.Events? = if owner ~= nil then clock.events else nil
    local tasks: {[thread]: Task} = {}
    -- The task this scheduler is resuming, which is the usual caller of the
    -- scope's functions. It is in `tasks`, so they need not look it up there.
    -- Comparing two threads is cheaper than comparing two scopes.
    local active: thread? = nil
    local order = 0
    local cancelled = false
    local closed = false
    local lastTime = 0
    -- True while `lastTime` is a reading the driver took after the last task
    -- stopped running, so the next job can use it. A reading taken while a
    -- task was still running is stale by however long that task ran on.
    local fresh = false

    -- Tasks due now run in arrival order. Arrivals during a pass over
    -- `current` collect in `incoming`, so both arrays stay dense.
    local current: {Task} = {}
    local position = 1
    local count = 0
    local incoming: {Task} = {}
    local arrivals = 0
    -- Timed waits form a binary heap ordered by deadline, then arrival.
    local heap: {Task} = {}
    local timers = 0
    local parked: {[number]: Task} = {}
    local parkedCount = 0
    local slots = 0
    local fired: {number} = {}

    local function readClock(): number
        local now = unyielding(clock.now) -- CHANGED
        if not (type(now) == "number" and now >= lastTime and now < math.huge) then
            error(CLOCK_RANGE)
        end
        lastTime = now
        return now
    end

    local function siftUp(task: Task, index: number)
        while index > 1 do
            local above = index // 2
            local parent = heap[above]
            if not before(task, parent) then
                break
            end
            heap[index] = parent
            parent.index = index
            index = above
        end
        heap[index] = task
        task.index = index
    end

    local function siftDown(task: Task, index: number)
        while true do
            local below = index * 2
            if below > timers then
                break
            end
            local child = heap[below]
            if below < timers and before(heap[below + 1], child) then
                below += 1
                child = heap[below]
            end
            if not before(child, task) then
                break
            end
            heap[index] = child
            child.index = index
            index = below
        end
        heap[index] = task
        task.index = index
    end

    local function removeTimer(task: Task)
        local index = task.index
        local last = heap[timers]
        heap[timers] = nil
        timers -= 1
        if index <= timers then
            if before(last, task) then
                siftUp(last, index)
            else
                siftDown(last, index)
            end
        end
    end

    -- Queue a task for `now + seconds`. The clock never runs backwards, so
    -- tasks due at the current reading already arrive in (deadline, order)
    -- sequence and skip the heap.
    local function schedule(task: Task, now: number, seconds: number, started: number | false)
        local deadline = now + seconds
        if not (deadline < math.huge) then
            error(DEADLINE_RANGE)
        end
        if closed then
            return -- CHANGED: the clock's own code closed the scope
        end
        order += 1
        task.deadline = deadline
        task.order = order
        task.started = started
        if deadline == now then
            task.state = READY
            arrivals += 1
            incoming[arrivals] = task
        else
            task.state = TIMER
            timers += 1
            siftUp(task, timers)
        end
    end

    local function park(task: Task, event: any, abandon: any)
        assert(abandon == nil or type(abandon) == "function", "task event cleanup must be a function")
        local host = events
        if host == nil then
            schedule(task, readClock(), EVENT_POLL, false)
        else
            -- CHANGED: `arm` can park another task, so this one keeps its slot
            slots += 1
            local slot = slots
            local fires = unyielding(host.arm, owner, event, slot)
            if closed then
                return -- CHANGED
            end
            if fires then
                schedule(task, readClock(), 0, false)
            else
                task.state = PARKED
                task.index = slot
                parked[slot] = task
                parkedCount += 1
            end
            task.event = event
        end
        task.abandon = abandon or false
    end

    local function wake(woken: number)
        if woken == 0 then
            return
        end
        local now = readClock()
        fresh = true
        for index = 1, woken do
            local slot = fired[index]
            local task = parked[slot]
            if task ~= nil then
                parked[slot] = nil
                parkedCount -= 1
                schedule(task, now, 0, false)
            end
        end
    end

    local function resume(task: Task, elapsed: number?, driver: boolean)
        local worker = task.worker
        task.state = IDLE
        if task.event then
            task.event = false
        end
        if task.abandon then
            task.abandon = false
        end
        local outer, outerTask, outerScope = active, activeTask, activeScope
        active, activeTask, activeScope = worker, worker, scope
        local ok, yielded, detail, abandon = resumeWorker(worker, elapsed)
        active, activeTask, activeScope = outer, outerTask, outerScope
        if not ok then
            tasks[worker] = nil
            -- Preserve host error values, including the typed interrupt.
            local cause = yielded
            if driver and type(yielded) == "string" then
                local frames = string.gsub(debug.traceback(worker), "[^\n]+", "\t%0")
                frames = string.gsub(frames, "\n+$", "")
                cause = `{yielded}\nstack traceback:\n{frames}`
            end
            error(cause, 0)
        end
        -- Only `scope.wait` yields the private marker, so the task is suspended.
        if yielded == WAIT then
            -- CHANGED: a scope that closed while the task ran queues nothing
            if not cancelled and not closed then
                local now = unyielding(clock.now) -- CHANGED
                if not (type(now) == "number" and now >= lastTime and now < math.huge) then
                    error(CLOCK_RANGE)
                end
                lastTime = now
                -- Nothing runs between this reading and the driver's next job.
                fresh = driver
                local deadline = now + detail
                if not (deadline < math.huge) then
                    error(DEADLINE_RANGE)
                end
                if closed then
                    return -- CHANGED
                end
                order += 1
                task.deadline = deadline
                task.order = order
                task.started = now
                if deadline == now then
                    task.state = READY
                    arrivals += 1
                    incoming[arrivals] = task
                else
                    task.state = TIMER
                    timers += 1
                    siftUp(task, timers)
                end
            end
        elseif status(worker) == "dead" then
            tasks[worker] = nil
        elseif not cancelled then
            if yielded == EVENT then
                -- A provider waits for its host event instead of a duration.
                if not closed then -- CHANGED
                    park(task, detail, abandon)
                    fresh = false
                end
            else
                tasks[worker] = nil
                close(worker)
                error("scheduled tasks must yield through scope.wait", 0)
            end
        end
    end

    local function cancelTask(task: Task): boolean
        local state = task.state
        if state == IDLE or closed then
            return false
        end
        local host = events
        if state == TIMER then
            removeTimer(task)
        elseif state == PARKED then
            -- CHANGED: a second cancel after `disarm` failed counts it once
            if parked[task.index] == task then
                parked[task.index] = nil
                parkedCount -= 1
            end
        end
        if host ~= nil and (state == PARKED or (state == READY and task.event)) then
            local index, arrival = task.index, task.order
            if state == PARKED then
                host.disarm(owner, task.event, index)
            else
                -- The event already chose this task. Offer it to another waiter.
                host.pass(task.event)
            end
            -- CHANGED: the host can wait, and the task or its scope can end
            -- or go on in the meantime
            if closed then
                local cleanup = task.abandon
                task.abandon = false
                if cleanup then
                    cleanup()
                end
                return true
            elseif tasks[task.worker] ~= task then
                return true
            elseif task.state ~= state or task.index ~= index or task.order ~= arrival then
                return cancelTask(task)
            end
        end
        -- A ready task leaves its queue when the driver reaches it.
        task.state = IDLE
        local abandon = task.abandon
        task.event = false
        task.abandon = false
        local worker = task.worker
        tasks[worker] = nil
        close(worker)
        if abandon then
            abandon()
        end
        return true
    end

    local function makeTask(callback: Callback): (Task, Handle)
        if cancelled or closed then
            error(SCOPE_CLOSED)
        end
        local worker = create(callback)
        local task: Task = {
            worker = worker,
            state = IDLE,
            deadline = 0,
            order = 0,
            started = false,
            index = 0,
            event = false,
            abandon = false,
        }
        tasks[worker] = task
        local handle: Handle = table.freeze({
            cancel = function(): boolean
                return cancelTask(task)
            end,
        })
        return task, handle
    end

    local function spawn(callback: Callback): Handle
        local task, handle = makeTask(callback)
        resume(task, nil, false)
        return handle
    end

    local function delay(seconds: number, callback: Callback): Handle
        if not (seconds >= 0 and seconds < math.huge) then
            error(DURATION_RANGE)
        end
        local task, handle = makeTask(callback)
        schedule(task, readClock(), seconds, false)
        return handle
    end

    local function wait(seconds: number?, ...: any): number
        local caller = running()
        -- CHANGED: the main thread, which is nil here, is no task
        if caller == nil or (caller ~= active and tasks[caller] == nil) then
            error("scope.wait requires a task owned by this scope")
        end
        if not isyieldable() then
            error("scope.wait needs a yieldable callback; put task.with_timeout around task.scope")
        end
        local duration = seconds or 0
        if type(duration) == "userdata" then
            -- A provider module waits for its host event, and may pass a
            -- function to call if the task is cancelled. See `Clock.events`.
            return yield(EVENT, duration, (...))
        end
        if not (duration >= 0 and duration < math.huge) then
            error(DURATION_RANGE)
        end
        return yield(WAIT, duration)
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
            if cancelled or closed then
                error(SCOPE_CLOSED)
            end
            local caller = running()
            if caller == nil or (caller ~= active and tasks[caller] == nil) then -- CHANGED
                error("scope resources require a task owned by this scope")
            end
            if owner == nil then
                error("task scope has no host resource owner")
            end
            return owner
        end,
    })

    local function drive()
        local root = create(function()
            body(scope)
        end)
        local rootTask: Task = {
            worker = root,
            state = IDLE,
            deadline = 0,
            order = 0,
            started = false,
            index = 0,
            event = false,
            abandon = false,
        }
        tasks[root] = rootTask
        resume(rootTask, nil, true)
        local host = events
        local turns = 0
        while not cancelled do
            -- Select the earliest queued task, by deadline and then arrival.
            local job: Task? = nil
            while true do
                if position > count then
                    if arrivals == 0 then
                        break
                    end
                    table.clear(current)
                    current, incoming = incoming, current
                    count = arrivals
                    arrivals = 0
                    position = 1
                end
                local candidate = current[position]
                if candidate.state == READY then
                    job = candidate
                    break
                end
                -- Cancelled while it was queued.
                position += 1
            end
            local timer = heap[1]
            if timer ~= nil and (job == nil or before(timer, job)) then
                job = timer
            end
            if job == nil then
                if parkedCount == 0 or host == nil then
                    break
                end
                -- Only a host event can make progress.
                turns = 0
                wake(host.wait(owner, nil, fired))
                continue
            end

            -- A task that just waited read the clock a moment ago.
            local chosen, place = job.order, job.state
            local now = if fresh then lastTime else readClock()
            fresh = false
            if job.state ~= place or job.order ~= chosen then
                continue -- CHANGED: the clock's own code cancelled the task
            end
            if now < job.deadline then
                if host ~= nil then
                    turns = 0
                    wake(host.wait(owner, job.deadline, fired))
                    continue
                end
                local selected = job.order
                clock.wait_until(job.deadline)
                now = readClock()
                fresh = false
                -- The host can cancel the scope or the selected task while waiting.
                if cancelled or job.state == IDLE or job.order ~= selected then
                    continue
                end
                assert(now >= job.deadline, "task clock returned before the deadline")
            elseif host ~= nil then
                turns += 1
                if turns >= EVENT_TURN then
                    turns = 0
                    local selected = job.order
                    -- Woken tasks queue behind the work that is already due.
                    wake(host.wait(owner, now, fired))
                    -- The host can cancel the scope or the selected task while waiting.
                    if cancelled or job.state == IDLE or job.order ~= selected then
                        continue
                    end
                end
            end
            fresh = false
            if job.state == READY then
                position += 1
            else
                removeTimer(job)
            end
            local started = job.started
            resume(job, if started then now - started else nil, true)
        end
    end

    local ok, failure = pcall(drive)
    -- CHANGED: a driver that moved between coroutines put back a dead task
    active = nil
    closed = true
    for worker, task in tasks do
        task.state = IDLE
        if status(worker) == "suspended" then
            close(worker)
        end
    end
    table.clear(tasks)
    table.clear(current)
    table.clear(incoming)
    table.clear(heap)
    table.clear(parked)
    if not ok then
        error(failure, 0)
    end
    return if cancelled then "cancelled" else "completed"
end

local function runScope(ctx: types.Context, body: (Scope) -> ()): Status
    local withResources = ctx.task.with_resources
    if withResources == nil then
        return driveScope(ctx, body, nil)
    end
    return withResources(function(owner)
        return driveScope(ctx, body, owner)
    end)
end

local function withTimeout<R...>(ctx: types.Context, seconds: number, body: () -> (R...)): (R...)
    local run = assert(ctx.task.with_timeout, "task host does not support operation deadlines")
    return run(seconds, body)
end

local function currentScope(): Scope?
    return if running() == activeTask then activeScope else nil
end

return table.freeze({scope = runScope, with_timeout = withTimeout, current_scope = currentScope})
