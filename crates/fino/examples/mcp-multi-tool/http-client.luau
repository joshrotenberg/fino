--!strict
local mcp = require("@fino/mcp")

local function main(ctx: mcp.HttpContext, argv: mcp.Args)
    assert(#argv == 1, "expected ENDPOINT")
    local settings: mcp.Settings = {timeout_ms = 6000, on_progress = nil}
    mcp.with_http(ctx, argv[1], function(client: mcp.Client): boolean
        local names = {}
        for _, tool in client.list_tools() do
            names[tool.name] = true
        end
        assert(names.echo and names.slow, "expected both tools")
        local timed = client.call_tool("slow", {busy = true})
        assert(timed.isError, "expected the slow tool's deadline")
        local slow = assert(client.call_tool("slow", {}).structuredContent)
        local echo = assert(client.call_tool("echo", {text = "after deadline"}).structuredContent)
        assert(slow.calls == 2 and echo.text == "after deadline")
        return true
    end, settings)
end

return {main = main}
