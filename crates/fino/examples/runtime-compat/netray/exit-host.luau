--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")

type Process = {
    read args: host.Args,
    read exit: (number?) -> never,
}

local function invoke(argv: host.Args, body: (Process) -> ()): number
    local worker = coroutine.create(body)
    local token = {}
    local process: Process = table.freeze({
        args = table.freeze(table.clone(argv)),
        exit = function(code: number?): never
            assert(coroutine.running() == worker, "exit outside NetRay worker")
            assert(coroutine.isyieldable(), "exit requires a yieldable call")
            coroutine.yield(token, code or 0)
            error("exited worker resumed", 0)
        end,
    })

    local ok, signal, code = coroutine.resume(worker, process)
    if not ok then
        error(signal, 0)
    end
    -- Both qualified paths must reach process.exit, including nested help.
    assert(coroutine.status(worker) == "suspended", "NetRay returned without exiting")
    local closed, reason = coroutine.close(worker)
    assert(closed, reason)
    assert(rawequal(signal, token), "unexpected yield from NetRay")
    assert(code == 0 or code == 1, "unexpected NetRay status")
    return code
end

return function(ctx: host.Context, argv: host.Args, outcome: {rejected: boolean?}, body: (Process) -> ())
    local owner: unknown
    local sibling: thread? = nil
    local paths: {string} = {}
    local code: number? = nil
    local status = task.scope(ctx, function(scope)
        owner = scope.resource_owner()
        local directory = fs.temp_dir(ctx, scope, ".")
        local file = fs.temp_file(ctx, scope, ".")
        paths = {directory, file}
        assert(assert(fs.metadata(ctx, directory)).kind == "directory")
        assert(assert(fs.metadata(ctx, file)).kind == "file")
        scope.spawn(function()
            sibling = coroutine.running()
            scope.wait(5)
            error("cancelled sibling resumed")
        end)
        assert(coroutine.status(assert(sibling)) == "suspended")
        code = invoke(argv, body)
        assert(scope.cancel())
    end)

    assert(status == "cancelled")
    assert(coroutine.status(assert(sibling)) == "dead")
    assert(#paths == 2)
    for _, path in paths do
        assert(fs.metadata(ctx, path) == nil, path)
    end
    local ok, err = pcall(ctx.fs.watch, owner, ".", false)
    assert(not ok and string.find(tostring(err), "task resource scope is closed", 1, true))
    assert(code ~= nil)
    outcome.rejected = code == 1
end
