--!strict
-- Generated from MCP tools/list by generate-wrapper.luau.
local mcp = require("@fino/mcp")

export type Args = { ["file"]: string }
export type Output = { ["bytes"]: number, ["file"]: string, ["lines"]: number, ["words"]: number }

local function call(client: mcp.Client, args: Args): Output
    local reply = client.call_tool("file_summary_lisp", { ["file"] = args["file"] })
    if reply.isError then
        local first = reply.content[1]
        error(if first and type(first.text) == "string" then first.text else "MCP tool call failed", 2)
    end
    local row = assert(reply.structuredContent, "missing MCP structuredContent")
    assert(type(row["bytes"]) == "number", "unexpected result field: bytes")
    assert(type(row["file"]) == "string", "unexpected result field: file")
    assert(type(row["lines"]) == "number", "unexpected result field: lines")
    assert(type(row["words"]) == "number", "unexpected result field: words")
    return row :: Output
end

return {
    call = call,
    description = "Count bytes, lines, and words in one file in the configured directory.",
    argsType = "{ [\"file\"]: string }",
    outputType = "{ [\"bytes\"]: number, [\"file\"]: string, [\"lines\"]: number, [\"words\"]: number }",
}
