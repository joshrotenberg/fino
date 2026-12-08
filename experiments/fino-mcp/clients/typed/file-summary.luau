--!strict
-- fino: script
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local summary = require("./file-summary-tool")

local function main(ctx: mcp.Context, argv: mcp.Args): string
    assert(#argv == 3, "expected RUNNER DIRECTORY FILENAME")
    local options = {command = argv[1], args = {"mcp", "serve", "--root", argv[2]}}
    return mcp.with_stdio(ctx, options, function(client: mcp.Client): string
        return json.encode(summary.call(client, {file = argv[3]}))
    end)
end

return main(...)
