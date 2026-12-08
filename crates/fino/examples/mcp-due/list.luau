--!strict
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local session_list = require("./session-list")
local view = require("./session-view")

local function main(ctx: view.Context, argv: mcp.Args): view.Summary
    assert(#argv == 2, "expected DUE DIRECTORY")
    local options = {command = argv[1], args = {"mcp", "--cwd", argv[2]}}
    local result = mcp.with_stdio(ctx, options, function(client: mcp.Client)
        return session_list.call(client, {
            here = true,
            n = 3,
            prompt_chars = 1,
            state = {"at-rest", "idle", "waiting", "working"},
        })
    end)
    local report = view.summarize(result)
    ctx.io["write-line"](json.encode(report))
    return report
end

return {main = main}
