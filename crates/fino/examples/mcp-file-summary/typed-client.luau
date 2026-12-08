--!strict
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local summary = require("./file-summary-tool")
local types = require("./types")

local function main(ctx: types.Context, argv: mcp.Args): summary.Output
    assert(#argv == 4, "expected RUNNER DIRECTORY TOOL FILENAME")
    local options = {
        command = argv[1],
        args = {"--mcp", "mcp", "serve", "--root", argv[2], argv[3]},
    }
    local row = mcp.with_stdio(ctx, options, function(client: mcp.Client)
        return summary.call(client, {file = argv[4]})
    end)
    ctx.io["write-line"](json.encode(row))
    return row
end

return {main = main}
