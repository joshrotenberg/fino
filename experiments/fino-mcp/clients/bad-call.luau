--!strict
local mcp = require("@fino/mcp")

return {
    summarize = function(client: mcp.Client)
        return client.call_tool("file_summary_lisp", 42)
    end,
}
