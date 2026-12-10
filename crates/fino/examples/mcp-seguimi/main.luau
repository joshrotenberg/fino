--!strict
local fs = require("@fino/fs")
local io = require("@fino/io-types")
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local checkpoint = require("./checkpoint")
local review = require("./review")

type Context = checkpoint.Context & io.OutputContext & mcp.Context

local function main(ctx: Context, argv: mcp.Args)
    assert(#argv == 4 or #argv == 5, "expected DUE WORKSPACE FULL_SESSION_ID CHECKPOINT [claude|codex]")
    local reviewer = argv[5] or "claude"
    assert(reviewer == "claude" or reviewer == "codex", "expected reviewer claude or codex")
    local session, path = argv[3], argv[4]
    local previous, original = checkpoint.read(ctx, path)
    assert(previous == nil or previous.session_id == session, "checkpoint belongs to another session")
    local settings: mcp.Settings = {timeout_ms = 35000}
    local report = mcp.with_stdio(ctx, {command = argv[1], args = {"mcp", "--cwd", argv[2]}}, function(client: mcp.Client)
        local result, changed = review.run(client, session, reviewer, previous)
        if changed then
            local _, current = checkpoint.read(ctx, path)
            assert(current == original, "review checkpoint changed while the reviewer was running")
            fs.write(ctx, path, json.encode(result) .. "\n")
        end
        return result
    end, settings)
    ctx.io["write-line"](json.encode(report))
end

return {main = main}
