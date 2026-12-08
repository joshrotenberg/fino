--!strict
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local types = require("./types")

local function main(ctx: types.Context, argv: mcp.Args)
    assert(#argv == 4, "expected RUNNER DIRECTORY TOOL FILENAME")
    local options = {
        command = argv[1],
        args = {"--mcp", "mcp", "serve", "--root", argv[2], argv[3]},
    }
    local report = mcp.with_stdio(ctx, options, function(client: mcp.Client)
        local tools = client.list_tools()
        assert(#tools == 1 and tools[1].name == "file_summary", "expected to discover file_summary")
        return {tools = tools, result = client.call_tool(tools[1].name, {file = argv[4]})}
    end)
    ctx.io["write-line"](json.encode(report))
    return report
end

return {main = main}
