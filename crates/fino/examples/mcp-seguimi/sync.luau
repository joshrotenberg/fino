--!strict
local io = require("@fino/io-types")
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local checkpoint = require("./checkpoint")
local follower = require("./follower")
local review = require("./review")

type Context = follower.Context & io.OutputContext & mcp.Context
local HISTORY_WINDOW = 17

local function nextTurn(history: {review.Turn}, previous: follower.State?): review.Turn?
    if previous == nil then
        local turn = assert(history[#history], "expected an observed turn")
        assert(turn.status == "ended", "cannot start following until the latest turn completes")
        return turn
    end

    local anchored = false
    for _, turn in history do
        if turn.number == previous.through_turn then
            assert(turn.status == "ended" and turn.ended_at == previous.ended_at, "reviewed turn differs from the follower checkpoint")
            anchored = true
        elseif anchored then
            if turn.status == "open" then return nil end
            if turn.status == "ended" then return turn end
        end
    end
    assert(anchored, "reviewed turn is missing from the recent history window")
    return nil
end

local function main(ctx: Context, argv: mcp.Args)
    assert(#argv == 4 or #argv == 5, "expected DUE WORKSPACE FULL_SESSION_ID FOLLOWER [claude|codex]")
    local workspace = checkpoint.string_field(argv[2], "workspace", 4096)
    local session = checkpoint.string_field(argv[3], "session ID", 128)
    local path = argv[4]
    local previous, original = follower.read(ctx, path)
    local reviewer = argv[5] or (if previous then previous.reviewer else "claude")
    assert(reviewer == "claude" or reviewer == "codex", "expected reviewer claude or codex")
    if previous then
        assert(workspace == previous.workspace and session == previous.session_id and reviewer == previous.reviewer,
            "workspace, session or reviewer differs from the follower checkpoint")
    end

    local settings: mcp.Settings = {timeout_ms = 35000}
    local state = mcp.with_stdio(ctx, {command = argv[1], args = {"mcp", "--cwd", workspace}}, function(client: mcp.Client): follower.State
        local history = review.observe(client, session, if previous then HISTORY_WINDOW else 1)
        local turn = nextTurn(history, previous)
        if turn == nil then return assert(previous) end
        local report = review.perform(client, session, reviewer, turn, if previous then previous.reviewer_session_id else nil)
        local updated = follower.advance(workspace, previous, report)
        follower.save(ctx, path, original, updated)
        return updated
    end, settings)
    ctx.io["write-line"](json.encode({session_id = state.session_id, through_turn = state.through_turn, pending = #state.pending}))
end

return {main = main}
