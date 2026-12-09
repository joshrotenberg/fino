--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")

local ctx, args = host.arguments(...)
local parent = args[1]
local function run(outcome: "completed" | "error" | "cancelled")
    local paths: {string} = {}
    local ok, result = pcall(function()
        return task.scope(ctx, function(scope)
            local scratch = fs.temp_dir(ctx, scope, parent)
            local file = fs.temp_file(ctx, scope, parent)
            local nested = fs.temp_file(ctx, scope, scratch)
            local report = ctx.path.join(scratch, "report.bin")
            paths = {scratch, file, nested, report}

            local payload = string.char(0, 255, 10)
            local info = assert(fs.metadata(ctx, file))
            assert(info.kind == "file" and info.size == 0)
            assert(assert(fs.metadata(ctx, scratch)).kind == "directory")
            fs.write(ctx, file, payload)
            fs.write(ctx, nested, payload)
            fs.write(ctx, report, payload)
            assert(ctx.fs.read(file) == payload and ctx.fs.read(report) == payload)

            if outcome == "error" then
                error("fixture scope failure")
            elseif outcome == "cancelled" then
                scope.defer(function()
                    error("cancelled work resumed")
                end)
                assert(scope.cancel())
            end
        end)
    end)
    if outcome == "error" then
        assert(not ok and string.find(tostring(result), "fixture scope failure", 1, true))
    else
        assert(ok, tostring(result))
        assert(result == outcome)
    end
    assert(#paths == 4)
    for _, path in paths do
        assert(fs.metadata(ctx, path) == nil, path)
    end
    print(outcome)
end

run("completed")
run("error")
run("cancelled")
run("completed")
