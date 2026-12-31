--!strict
-- Cleans up when the harness is killed. After Ctrl-C and SIGTERM, task scopes
-- stop the children and remove the temporary directories. After SIGKILL
-- nothing of that runs. So a small shell listens on a pipe the harness holds:
-- when the pipe closes, however that happened, it stops the process groups
-- that are still running and removes the directories it was told about. The
-- shell has a session of its own, because Fino's children end with it.
local system = require("./system")
local task = require("@fino/task")

local LISTEN = [[
groups=
set --
while read -r verb value; do
    case $verb in
        run) groups="$groups $value" ;;
        end)
            left=
            for group in $groups; do [ "$group" = "$value" ] || left="$left $group"; done
            groups=$left ;;
        remove) set -- "$@" "$value" ;;
    esac
done
if [ -n "$groups" ]; then
    for group in $groups; do kill -s TERM -- "-$group"; done
    sleep 1
    for group in $groups; do kill -s KILL -- "-$group"; done
fi
for directory do rm -rf -- "$directory"; done
]]

export type Guard = {
    read started: (group: number) -> (),
    read ended: (group: number) -> (),
    read protect: (directory: string) -> (), -- remove it if the harness is killed
}

local function start(ctx: system.Context, scope: task.Scope): Guard
    -- The handle of `@fino/process` belongs to the task that made it, and the
    -- programs run in scopes of their own; the pipe under it has no such rule.
    local pipes = ctx.process.spawn(scope.resource_owner(), {"setsid", "/bin/sh", "-c", `exec 2>/dev/null\n{LISTEN}`})
    local function tell(verb: string, value: string | number)
        local line = `{verb} {value}\n`
        assert(pipes.try_write(line, 0) == #line, "the guard stopped listening")
    end
    return {
        started = function(group)
            tell("run", group)
        end,
        ended = function(group)
            tell("end", group)
        end,
        protect = function(directory)
            tell("remove", directory)
        end,
    }
end

return {start = start}
