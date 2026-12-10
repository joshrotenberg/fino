--!strict
local io = require("@fino/io")
local json = require("@fino/json")
local mcp = require("@fino/mcp")

local ioTypes = require("@fino/io-types")

type Context = ioTypes.OutputContext & mcp.Context

local function main(ctx: Context, argv: mcp.Args)
    assert(#argv == 3, "expected RUNNER INPUT_DIRECTORY ARTIFACT")
    local report = mcp.with_stdio(ctx, {
        command = argv[1],
        args = {"--mcp", "mcp", "serve", "--root", argv[2], "--artifact", argv[3]},
    }, function(client: mcp.Client)
        local tools = client.list_tools()
        assert(#tools == 1 and tools[1].name == "file_summary", "expected file_summary")
        local result = client.call_tool("file_summary", {file = "notes.txt"})
        assert(not result.isError, "declared input failed")
        local value = assert(result.structuredContent, "missing structured result")
        return {
            tool = tools[1],
            value = value,
            rejected_missing = client.call_tool("file_summary", {file = "private.txt"}).isError == true,
            rejected_traversal = client.call_tool("file_summary", {file = "../outside-grant.txt"}).isError == true,
        }
    end)
    io["write-line"](ctx, json.encode(report))
end

return {main = main}
