--!strict
local json = require("@fino/json")

export type Args = {string}
export type Options = {command: string, args: Args}
type RawSession = {list_tools: () -> string, call_tool: (string, string) -> string}
export type Context = {mcp: {with_stdio: <T>(Options, (RawSession) -> T) -> T}}
type Object = {[string]: unknown}
export type Tool = {name: string, description: string?, inputSchema: Object, outputSchema: Object?}
export type Result = {isError: boolean?, structuredContent: Object?, content: {Object}}
export type Client = {
    list_tools: () -> {Tool},
    call_tool: (string, Object) -> Result,
}

local function with_stdio<T>(ctx: Context, options: Options, use: (Client) -> T): T
    return ctx.mcp.with_stdio(options, function(raw: RawSession): T
        return use({
            list_tools = function(): {Tool}
                return json.decode(raw.list_tools()) :: {Tool}
            end,
            call_tool = function(name: string, arguments: Object): Result
                return json.decode(raw.call_tool(name, json.encode(arguments))) :: Result
            end,
        })
    end)
end

return {with_stdio = with_stdio}
