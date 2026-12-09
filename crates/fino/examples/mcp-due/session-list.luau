--!strict
-- Generated from MCP tools/list by generate-wrapper.luau.
local mcp = require("@fino/mcp")
local json = require("@fino/json")

export type Args = {
    ["all"]: boolean?,
    ["exclude"]: string?,
    ["files"]: boolean?,
    ["here"]: boolean?,
    ["hours"]: number?,
    ["n"]: number?,
    ["prompt_chars"]: number?,
    ["state"]: {("at-rest" | "cut-off" | "exited" | "idle" | "taken" | "waiting" | "working")}?,
}
-- This tool does not publish an output schema.
export type Output = {[string]: unknown}

local function call(client: mcp.Client, args: Args): Output
    local reply = client.call_tool("session_list", {
        ["all"] = args["all"],
        ["exclude"] = args["exclude"],
        ["files"] = args["files"],
        ["here"] = args["here"],
        ["hours"] = args["hours"],
        ["n"] = args["n"],
        ["prompt_chars"] = args["prompt_chars"],
        ["state"] = if args["state"] == nil then nil else json.array(args["state"]),
    })
    if reply.isError then
        local first = if type(reply.content) == "table" then reply.content[1] else nil
        error(if type(first) == "table" and type(first.text) == "string" then first.text else "MCP tool call failed", 2)
    end
    local row = reply.structuredContent
    assert(type(row) == "table", "expected MCP structuredContent object")
    assert(not json.is_array(row), "expected MCP structuredContent object")
    for key in row do assert(type(key) == "string", "expected MCP structuredContent object") end
    return row :: Output
end

return {call = call}
