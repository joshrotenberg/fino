--!strict
-- fino: script
-- The compatibility verifier supplies a disposable source file.
local host = require("@fino/host")
local http = require("@fino/http")
local sse = require("@fino/sse")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local url, source = assert(args[1]), assert(args[2])
local original = ctx.fs.read(source)

task.with_timeout(ctx, 5, function()
    task.scope(ctx, function(scope)
        local watch = sse.open(ctx, scope, url .. "/watch")
        assert(assert(watch.next()).event == "checksum")
        ctx.fs.remove_file(source)
        -- Drain any records already queued and require a clean EOF.
        local event = watch.next()
        while event do
            assert(event.event == "checksum")
            event = watch.next()
        end

        local function expectUnavailable()
            local response = http.request(ctx, scope, url .. "/snapshot")
            assert(response.status == 503 and response.read() == nil, "expected an empty 503")
        end

        expectUnavailable()
        ctx.fs.write(source, string.rep("x", 16 * 1024 * 1024 + 1))
        expectUnavailable()
        ctx.fs.write(source, original)
    end)
end)
