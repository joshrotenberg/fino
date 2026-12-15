--!strict
local contract = require("./contract")

local function run(renderTile: contract.RenderTile)
    local request: contract.Request = { width = 1, yStart = 0, yEnd = 1, aovs = false }
    local results = table.pack(renderTile(request))
    assert(results.n == 1, "expected exactly one reply")
    local reply: contract.Reply = results[1]
    assert(not rawequal(reply, request) and request.width == 1)
    assert(reply.color == "\x00\x00\x80\x3e\x00\x00\x00\x3f\x00\x00\x80\x3f")
    assert(reply.albedo == "" and reply.normal == "")
    assert(reply.stats.directClamped == 0 and reply.stats.directTests == 1)
    print("one tile reply, 12 RGB bytes")
end

return { run = run }
