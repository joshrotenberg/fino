--!strict
local io = require("@fino/io-types")
local json = require("@fino/json")
local follower = require("./follower")

type Context = follower.Context & io.OutputContext

local function main(ctx: Context, argv: {string})
    assert((argv[1] == "pending" and #argv == 2) or (argv[1] == "ack" and #argv == 3),
        "expected pending FOLLOWER or ack FOLLOWER CURSOR")
    local path = argv[2]
    local state, original = follower.read(ctx, path)
    assert(state ~= nil, "follower checkpoint does not exist")
    if argv[1] == "ack" then
        assert(string.match(argv[3], "^%d+$"), "invalid delivery cursor")
        if follower.acknowledge(state, tonumber(argv[3])) then
            follower.save(ctx, path, original, state)
        end
    end
    ctx.io["write-line"](json.encode({session_id = state.session_id, acknowledged = state.acknowledged, pending = state.pending}))
end

return {main = main}
