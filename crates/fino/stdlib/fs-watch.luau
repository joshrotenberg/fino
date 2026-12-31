--!strict
local types = require("@fino/fs-types")
local task = require("@fino/task-types")
local check = require("@fino/context-check").check

export type Watch = {
    read poll: () -> boolean,
    read next: () -> (),
}

local function watch(ctx: types.WatchContext, scope: task.Scope, directory: string, recursive: boolean?): Watch
    check(ctx, "fs", "fs.watch")
    -- The standard provider also returns a host event that fires on a change.
    local start: any = assert(ctx.fs.watch, "file system provider does not support fs.watch")
    local changed: () -> boolean, noticed: unknown? = start(scope.resource_owner(), directory, recursive)
    local function poll(): boolean
        scope.resource_owner()
        return changed()
    end
    return table.freeze({
        poll = poll,
        next = function()
            while not poll() do
                if noticed == nil then
                    scope.wait(0.01)
                else
                    -- The scheduler takes a host event in place of a duration.
                    (scope.wait :: any)(noticed)
                end
            end
        end,
    })
end

return {watch = watch}
