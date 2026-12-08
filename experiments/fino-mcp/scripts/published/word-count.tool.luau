--!strict
local mcp = require("@fino/mcp")
local summary = require("@playground/file-summary")

type Args = {directory: string, file: string}

local function count(ctx: mcp.Context, args: Args): number
    return summary.summarize(ctx, args.directory, {file = args.file}).words
end

local function main(ctx: mcp.Context, argv: {string}): number
    return count(ctx, {directory = argv[1], file = argv[2]})
end

return {count = count, main = main}

-- fino-publish-v1 {"member":"count","contract":{"description":"Count whitespace-delimited words in a text document.","inputs":{"directory":"string","file":"string"},"returns":"number"}}
