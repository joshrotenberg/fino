--!strict
local mcp = require("@fino/mcp")
local summary = require("./file-summary-tool")

return {
    run = function(client: mcp.Client)
        return summary.call(client, {file = 42})
    end,
}
