--!strict
-- Static signature for the native scheduler core behind `@fino/task`.
local types = require("@fino/task-types")

-- `open` returns the scope a script sees, `run` and `finish`.
--
-- `run` first takes the function to run as the scope's first task. It runs
-- every task that is due and returns true when the host has to wait, until
-- the deadline or, without one, for an event. The next call takes how many
-- event slots the host stored in `fired`. It returns false when no task is
-- left or the scope is cancelled. `finish` closes the scope and every task it
-- still holds, and returns whether the scope was cancelled.
export type Open = (
    clock: types.Clock,
    events: types.Events?,
    owner: unknown,
    fired: {number}
) -> (types.Scope, (step: (() -> ()) | number) -> (boolean, number?), () -> boolean)

-- What a channel needs of its scope. A wait is named by the slot and the
-- arrival number that `listen` stores in the waiter. None of the last three
-- runs any Luau, so an interrupt cannot strike in the middle of one.
export type Listen = (waiter: any, seconds: number?, cleanup: () -> ()) -> ()
-- Ends a wait. Returns the task's new arrival number, or nil if it is over.
export type Rouse = (slot: number, order: number) -> number?
-- Ends the wait of this waiter and of those that its `after` leads to. Each gets
-- its new arrival number and `roused`. Cancelling a task after its wait has
-- ended does the same for the first of the waiter's `list`, and sets `freed` in
-- the list.
export type RouseAll = (waiter: any) -> ()
-- Whether the task still is where `listen` or `rouse` put it, and can go on.
export type Waits = (slot: number, order: number) -> boolean
-- Returns nothing for a value that is not a scope.
export type Listeners = (scope: types.Scope) -> (Listen?, Rouse, RouseAll, Waits)

-- The core raises its errors through `raise` and `checkDuration`, so they
-- name the module that passed them.
local function new(
    raise: (message: string) -> (),
    checkDuration: (seconds: any) -> (),
    traceback: (worker: thread, message: string) -> string
): (Open, () -> types.Scope?, Listeners)
    error("native task scheduler")
end

return {new = new}
