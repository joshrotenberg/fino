--!strict
local check = require("@fino/context-check").check
local channels = require("@fino/task-channel")
local core = require("@fino/task-core")
local types = require("@fino/task-types")

export type Handle = types.Handle
export type Scope = types.Scope
export type Context = types.Context
export type Status = types.Status
export type Channel<T> = types.Channel<T>

local DURATION_RANGE = "task duration must be finite and non-negative"

-- The scheduler is native: a scope's functions, its queues and its driver
-- are in `@fino/task-core`. Its errors are raised here, so they name this
-- module as the place a script's mistake was found.
local function raise(message: string): ()
    error(message)
end

-- Says what Luau says about a value that cannot be compared with a number.
local function checkDuration(seconds: any): ()
    if not (seconds >= 0 and seconds < math.huge) then
        error(DURATION_RANGE)
    end
end

-- A failed task's message gains the stack it failed on, in the form that
-- `src/errors.rs` removes when a script catches the error.
local function traceback(worker: thread, message: string): string
    local frames = string.gsub(debug.traceback(worker), "[^\n]+", "\t%0")
    frames = string.gsub(frames, "\n+$", "")
    return `{message}\nstack traceback:\n{frames}`
end

local open, runningScope, listeners = core.new(raise, checkDuration, traceback)
local currentScope: () -> Scope? = runningScope

local function driveScope(ctx: types.Context, body: (Scope) -> (), owner: unknown): Status
    local clock = ctx.task
    local events: types.Events? = if owner ~= nil then clock.events else nil
    local fired: {number} = {}
    local scope, run, finish = open(clock, events, owner, fired)
    -- The first error ends the scope. Closing it afterwards closes the tasks
    -- that still wait.
    local ok, failure = pcall(function()
        local host = events
        local waiting, deadline = run(function()
            body(scope)
        end)
        while waiting do
            if host ~= nil then
                waiting, deadline = run(host.wait(owner, deadline, fired))
            else
                clock.wait_until(deadline :: number)
                waiting, deadline = run(0)
            end
        end
    end)
    local cancelled = finish()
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

local function channel<T>(scope: types.Scope): types.Channel<T>
    return channels.open<<T>>(listeners, scope)
end

return table.freeze({
    scope = runScope, with_timeout = withTimeout, current_scope = currentScope, channel = channel,
})
