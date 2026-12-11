--!strict
-- fino: script
local host = require("@fino/host")
local json = require("@fino/json")
local sse = require("@fino/sse")
local task = require("@fino/task")
local sample = require("./sample")

local ctx, args = host.arguments(...)
local url = assert(args[1], "pass the printed service URL")

local function readSample(stream: sse.Stream, label: string)
    local event = assert(stream.next(), "stream ended before the checksum")
    assert(event.event == "checksum", "unexpected event")
    local row = sample.fromValue(json.decode(event.data))
    ctx.io["write-line"](string.format("%s %d %s", label, row.bytes, row.sha256))
end

task.with_timeout(ctx, 5, function()
    local status = task.scope(ctx, function(scope)
        local stream = sse.open(ctx, scope, url .. "/watch")
        readSample(stream, "watch")
        readSample(stream, "watch")
        scope.cancel()
    end)
    assert(status == "cancelled")
    task.scope(ctx, function(scope)
        local stream = sse.open(ctx, scope, url .. "/snapshot")
        readSample(stream, "snapshot")
        assert(stream.next() == nil, "expected a single snapshot")
    end)
end)
