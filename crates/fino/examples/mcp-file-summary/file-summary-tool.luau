--!strict
-- Generated from MCP tools/list by generate-wrapper.luau.
local mcp = require("@fino/mcp")

export type Args = {
    ["file"]: string,
}
export type Output = {
    ["bytes"]: number,
    ["file"]: string,
    ["lines"]: number,
    ["words"]: number,
}

local function call(client: mcp.Client, args: Args): Output
    local reply = client.call_tool("file_summary", {
        ["file"] = args["file"],
    })
    if reply.isError then
        local first = if type(reply.content) == "table" then reply.content[1] else nil
        error(if type(first) == "table" and type(first.text) == "string" then first.text else "MCP tool call failed", 2)
    end
    local row = reply.structuredContent
    assert(type(row) == "table", "expected MCP structuredContent object")
    assert(type(row["bytes"]) == "number" and row["bytes"] % 1 == 0, "unexpected result field: bytes")
    assert(type(row["file"]) == "string", "unexpected result field: file")
    assert(type(row["lines"]) == "number" and row["lines"] % 1 == 0, "unexpected result field: lines")
    assert(type(row["words"]) == "number" and row["words"] % 1 == 0, "unexpected result field: words")
    return row :: Output
end

return {call = call}
