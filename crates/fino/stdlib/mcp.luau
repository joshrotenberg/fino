--!strict
local json = require("@fino/json")
local check = require("@fino/context-check").check

export type Args = {string}
export type Progress = {progressToken: string | number, progress: number, total: number?, message: string?}
export type Options = {command: string, args: Args}
export type Settings = {
    read timeout_ms: number?,
    read on_progress: ((Progress) -> ())?,
}
export type Failure = {
    kind: "connect" | "transport" | "protocol" | "timeout" | "deadline"
        | "interrupted" | "invalid" | "runtime" | "busy",
    code: number?,
    message: string,
}
type RawSession = {list_tools: () -> string, call_tool: (string, string) -> string}
export type Context = {mcp: {
    with_stdio: <T>(Options, (RawSession) -> T, Settings?) -> T,
    read failure: ((unknown) -> Failure?)?,
}}
export type HttpContext = {mcp: {
    with_http: <T>(string, (RawSession) -> T, Settings?) -> T,
    read failure: ((unknown) -> Failure?)?,
}}
type ErrorContext = {read mcp: {read failure: ((unknown) -> Failure?)?}}
type Object = {[string]: unknown}
export type Tool = {name: string, description: string?, inputSchema: Object, outputSchema: Object?}
export type Result = {isError: boolean?, structuredContent: Object?, content: {Object}}
export type Client = {
    list_tools: () -> {Tool},
    call_tool: (string, Object) -> Result,
}

local function wrap<T>(raw: RawSession, use: (Client) -> T): T
    return use({
        list_tools = function(): {Tool}
            return json.decode(raw.list_tools()) :: {Tool}
        end,
        call_tool = function(name: string, arguments: Object): Result
            return json.decode(raw.call_tool(name, json.encode(arguments))) :: Result
        end,
    })
end

local function with_stdio<T>(ctx: Context, options: Options, use: (Client) -> T, settings: Settings?): T
    check(ctx, "mcp", "mcp.with_stdio")
    return ctx.mcp.with_stdio(options, function(raw: RawSession): T
        return wrap(raw, use)
    end, settings)
end

local function with_http<T>(ctx: HttpContext, url: string, use: (Client) -> T, settings: Settings?): T
    check(ctx, "mcp", "mcp.with_http")
    return ctx.mcp.with_http(url, function(raw: RawSession): T
        return wrap(raw, use)
    end, settings)
end

local function failure(ctx: ErrorContext, err: unknown): Failure?
    check(ctx, "mcp", "mcp.failure")
    local classify = ctx.mcp.failure
    return if classify then classify(err) else nil
end

return {with_stdio = with_stdio, with_http = with_http, failure = failure}
