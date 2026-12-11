--!strict
export type Error = { code: number, message: string, data: unknown? }
export type Message = {
    jsonrpc: "2.0",
    id: unknown?,
    method: string?,
    params: unknown?,
    result: unknown?,
    error: Error?,
}

local function encode(_message: unknown): string
    error("native JSON-RPC module")
end

local function decode(_text: string): (Message?, Error?)
    error("native JSON-RPC module")
end

return { encode = encode, decode = decode }
