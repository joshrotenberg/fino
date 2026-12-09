--!strict
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local io = require("@fino/io-types")

local function main(ctx: mcp.HttpContext & io.OutputContext, argv: mcp.Args)
    assert(#argv == 2, "expected ENDPOINT FILENAME")
    local report = mcp.with_http(ctx, argv[1], function(client: mcp.Client)
        local tools = client.list_tools()
        assert(#tools == 1 and tools[1].name == "file_summary", "expected to discover file_summary")
        return {tools = tools, result = client.call_tool(tools[1].name, {file = argv[2]})}
    end)
    ctx.io["write-line"](json.encode(report))
    return report
end

return {main = main}
