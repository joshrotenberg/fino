--!strict
local json = require("@fino/json")
local process = require("@fino/process")

type Object = {[string]: unknown}
export type Request = (method: string, params: Object) -> Object

local function object(value: unknown): Object
    assert(type(value) == "table", "expected a JSON object")
    return value :: Object
end

local function stdio(child: process.Child, maxLineBytes: number?): ((string) -> (), () -> string)
    local pending = ""
    local function receive(): string
        local parts: {string} = {}
        local length = 0
        while true do
            if pending == "" then pending = assert(child.read_stdout(), "Codex closed stdio") end
            local newline = string.find(pending, "\n", 1, true)
            local part = if newline then pending:sub(1, newline - 1) else pending
            length += #part
            assert(length <= (maxLineBytes or 2 * 1024 * 1024), "Codex response exceeded the history frame limit")
            table.insert(parts, part)
            if newline then
                pending = pending:sub(newline + 1)
                return table.concat(parts)
            end
            pending = ""
        end
    end
    return function(data) child.write(data .. "\n") end, receive
end

local function connect(name: string, send: (string) -> (), receive: () -> string, observe: (Object) -> ()): Request
    local nextId = 0
    local function request(method: string, params: Object): Object
        nextId += 1
        send(json.encode({id = nextId, method = method, params = params}))
        while true do
            local message = object(json.decode(receive()))
            if message.id == nextId and message.method == nil then
                if message.error ~= nil then
                    error(method .. " failed: " .. json.encode(message.error))
                end
                return object(message.result)
            end
            observe(message)
        end
    end

    request("initialize", {
        clientInfo = {name = name, version = "0.1.0"},
        capabilities = {experimentalApi = true},
    })
    send('{"method":"initialized"}')

    return request
end

return {stdio = stdio, connect = connect}
