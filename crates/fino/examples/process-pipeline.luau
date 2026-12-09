--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local literal = "fino | ; *" .. string.char(0, 255, 10)
local expected = "FINO | ; *" .. string.char(0, 255, 10)
local copies = 90000
local completed = task.scope(ctx, function(scope)
    local safety = scope.delay(8, function()
        error("pipeline transfer stalled")
    end)
    local pipeline = process.pipeline(ctx, scope, {
        {"/bin/sh", "-c", [=[printf '%s' "$PIPELINE_LABEL" >&2; /bin/cat; exit 7]=]},
        {"/usr/bin/tr", "a-z", "A-Z"},
        {"/bin/sh", "-c", "printf last >&2; /bin/cat; exit 3"},
    }, {env = {PIPELINE_LABEL = "first", LC_ALL = "C"}})
    scope.spawn(function()
        pipeline.write(string.rep(literal, copies))
        pipeline.close_stdin()
    end)
    local chunks: {string} = {}
    local chunk = pipeline.read_stdout(4096)
    while chunk ~= nil do
        assert(#chunk <= 4096)
        table.insert(chunks, chunk)
        chunk = pipeline.read_stdout(4096)
    end
    assert(table.concat(chunks) == string.rep(expected, copies))
    local first = pipeline.read_stderr(1, 5)
    local last = pipeline.read_stderr(3, 4)
    assert(first == "first" and last == "last")
    assert(pipeline.read_stderr(1) == nil and pipeline.read_stderr(2) == nil and pipeline.read_stderr(3) == nil)
    local stages = pipeline.wait()
    assert(#stages == 3 and stages[1].status == 7 and stages[2].success and stages[3].status == 3)
    assert(safety.cancel())
end)
assert(completed == "completed")
print("binary pipeline completed")

local cancelled = task.scope(ctx, function(scope)
    local safety = scope.delay(5, function()
        error("pipeline startup stalled")
    end)
    local command = {"/bin/sh", "-c", "printf r >&2; exec /bin/sleep 30"}
    local pipeline = process.pipeline(ctx, scope, {command, command})
    assert(pipeline.read_stderr(1, 1) == "r" and pipeline.read_stderr(2, 1) == "r")
    print(string.format("live %d %d", pipeline.pids[1], pipeline.pids[2]))
    assert(safety.cancel())
    scope.delay(0.02, function()
        assert(scope.cancel())
    end)
    pipeline.wait()
    error("pipeline exited before its scope deadline")
end)
assert(cancelled == "cancelled")
print("pipeline timeout settled")

local nextScope = task.scope(ctx, function(scope)
    local safety = scope.delay(5, function()
        error("follow-up pipeline stalled")
    end)
    local pipeline = process.pipeline(ctx, scope, {
        {"/usr/bin/printf", "%s", "literal | value"},
        {"/bin/cat"},
    })
    pipeline.close_stdin()
    local chunks: {string} = {}
    local chunk = pipeline.read_stdout()
    while chunk ~= nil do
        table.insert(chunks, chunk)
        chunk = pipeline.read_stdout()
    end
    assert(table.concat(chunks) == "literal | value")
    for _, stage in pipeline.wait() do
        assert(stage.success)
    end
    assert(safety.cancel())
end)
assert(nextScope == "completed")
print("follow-up pipeline completed")
