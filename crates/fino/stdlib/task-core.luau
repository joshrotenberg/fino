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

-- The core raises its errors through `raise` and `checkDuration`, so they
-- name the module that passed them.
local function new(
    raise: (message: string) -> (),
    checkDuration: (seconds: any) -> (),
    traceback: (worker: thread, message: string) -> string
): (Open, () -> types.Scope?)
    error("native task scheduler")
end

return {new = new}
