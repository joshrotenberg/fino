--!strict
-- An MCP tool that finds the lines with a word in a notes file below its root.
-- Usage: fino --mcp mcp serve --root NOTES_DIRECTORY mcp-notes.luau
-- Replaces: a FastMCP server with a `search_notes` tool around `Path.read_text` (Python)
local json = require("@fino/json")
local types = require("@fino/fs-types")

type Args = {file: string, text: string}
type Match = {line: number, text: string}

return {
    tool = {
        name = "search_notes",
        description = "Find the lines of a notes file that contain a text. Upper and lower case are the same.",
        input = {
            type = "object",
            properties = {
                file = {type = "string", description = "File name without a directory, such as notes.md"},
                text = {type = "string", minLength = 1},
            },
            required = {"file", "text"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {
                matches = {
                    type = "array",
                    items = {
                        type = "object",
                        properties = {line = {type = "integer"}, text = {type = "string"}},
                        required = {"line", "text"},
                    },
                },
            },
            required = {"matches"},
        },
    },
    run = function(args: Args, ctx: types.Context)
        -- An empty table would be sent as {} and break the output schema.
        local matches = json.array({} :: {Match})
        local wanted = string.lower(args.text)
        for number, line in string.split(ctx.fs.read(args.file), "\n") do
            if string.find(string.lower(line), wanted, 1, true) then
                table.insert(matches, {line = number, text = line})
            end
        end
        return {matches = matches}
    end,
}
