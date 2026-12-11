--!strict
local checkpoint = require("./checkpoint")
local follower = require("./follower")

local function main(ctx: follower.Context, argv: {string})
    assert(#argv == 3, "expected WORKSPACE REPORT FOLLOWER")
    local workspace = checkpoint.string_field(argv[1], "workspace", 4096)
    local report = assert(checkpoint.read(ctx, argv[2]), "review report does not exist")
    local path = argv[3]
    local previous, original = follower.read(ctx, path)
    if previous then
        assert(workspace == previous.workspace and report.session_id == previous.session_id,
            "workspace or observed session differs from the follower checkpoint")
        assert(report.reviewer == previous.reviewer and report.reviewer_session_id == previous.reviewer_session_id,
            "reviewer differs from the follower checkpoint")
        assert(report.turn > previous.through_turn, "review reports must be imported in increasing turn order")
    end
    follower.save(ctx, path, original, follower.advance(workspace, previous, report))
end

return {main = main}
