--!strict
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")

local command = [=[
printf 'ready\n'
IFS= read -r line || exit 9
printf 'echo:%s\n' "$line"
printf 'err:%s\n' "$line" >&2
if [ "$1" = hold ]; then
    IFS= read -r line
    exit 10
fi
if IFS= read -r line; then exit 11; fi
printf 'done\n'
exit 7
]=]

type Observe = (pid: number) -> ()

local function expect(read: (size: number?) -> string?, expected: string)
    local bytes = ""
    while #bytes < #expected do
        bytes ..= assert(read(#expected - #bytes), "unexpected end of child output")
    end
    assert(bytes == expected, string.format("expected %q, got %q", expected, bytes))
    print(string.sub(bytes, 1, -2))
end

local function exchange(ctx: host.Context, cancel: boolean, observe: Observe?): process.Child
    local owned: process.Child? = nil
    local phase = task.scope(ctx, function(scope)
        local deadline = scope.delay(5, function()
            error("child exchange exceeded its deadline")
        end)
        scope.spawn(function()
            local child = process.spawn(ctx, scope, {"/bin/sh", "-c", command, "live-child",
                if cancel then "hold" else "finish"})
            owned = child
            expect(child.read_stdout, "ready\n")
            local reply = if cancel then "first" else "second"
            child.write(reply .. "\n")
            expect(child.read_stdout, "echo:" .. reply .. "\n")
            expect(child.read_stderr, "err:" .. reply .. "\n")
            if cancel then
                if observe then
                    observe(child.pid)
                end
                assert(scope.cancel())
            else
                child.close_stdin()
                expect(child.read_stdout, "done\n")
                assert(child.read_stdout() == nil and child.read_stderr() == nil)
                local result = child.wait()
                assert(result.status == 7 and not result.success and result.signal == nil)
                assert(deadline.cancel())
            end
        end)
    end)
    assert(phase == (if cancel then "cancelled" else "completed"))
    print(if cancel then "first scope cancelled" else "second scope completed with status 7")
    return assert(owned)
end

local function first(ctx: host.Context, observe: Observe?): process.Child
    return exchange(ctx, true, observe)
end

local function second(ctx: host.Context): process.Child
    return exchange(ctx, false, nil)
end

local function main(ctx: host.Context)
    first(ctx, nil)
    second(ctx)
end

return {first = first, second = second, main = main}
