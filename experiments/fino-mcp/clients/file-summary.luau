--!strict
-- fino: script
local mcp = require("@fino/mcp")
local json = require("@fino/json")

local function main(ctx: mcp.Context, argv: mcp.Args): string
    assert(#argv == 3, "expected RUNNER DIRECTORY FILENAME")
    local options = {command = argv[1], args = {"mcp", "serve", "--root", argv[2]}}
    return mcp.with_stdio(ctx, options, function(client: mcp.Client): string
        local tools = client.list_tools()
        local results = {}
        for _, tool in tools do
            results[tool.name] = client.call_tool(tool.name, {file = argv[3]})
        end
        return json.encode({tools = tools, results = results})
    end)
end

return main(...)
