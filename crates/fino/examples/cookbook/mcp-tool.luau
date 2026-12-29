--!strict
-- One MCP tool: count the words in a string.
-- Serve: fino --mcp mcp serve --root . mcp-tool.luau
type Args = {text: string}

return {
    tool = {
        name = "word_count",
        description = "Count whitespace-separated words in a string.",
        input = {
            type = "object",
            properties = {text = {type = "string"}},
            required = {"text"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {words = {type = "integer", minimum = 0}},
            required = {"words"},
            additionalProperties = false,
        },
    },
    run = function(args: Args)
        local words = 0
        for _ in string.gmatch(args.text, "%S+") do
            words += 1
        end
        return {words = words}
    end,
}
