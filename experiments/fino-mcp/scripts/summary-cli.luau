--!strict
local mcp = require("@fino/mcp")
local summary = require("../clients/typed/file-summary-tool")

local function summarize(ctx: mcp.Context, directory: string, args: summary.Args): summary.Output
    local options = {command = "fino", args = {"mcp", "serve", "--root", directory}}
    return mcp.with_stdio(ctx, options, function(client: mcp.Client): summary.Output
        return summary.call(client, args)
    end)
end

local function run(ctx: mcp.Context, directory: string, args: summary.Args): string
    local row = summarize(ctx, directory, args)
    return string.format("%s\t%d\t%d\t%d", row.file, row.bytes, row.lines, row.words)
end

return {
    run = run,
    summarize = summarize,
    discovery = {
        summarize = {
            description = summary.description,
            signature = string.format("(ctx: mcp.Context, directory: string, args: %s) -> %s", summary.argsType, summary.outputType),
        },
    },
}
