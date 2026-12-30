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
    local changed = ctx.fs.watch(scope.resource_owner(), directory, recursive)
    local function poll(): boolean
        scope.resource_owner()
        return changed()
    end
    return table.freeze({
        poll = poll,
        next = function()
            while not poll() do
                scope.wait(0.01)
            end
        end,
    })
end

return {watch = watch}
