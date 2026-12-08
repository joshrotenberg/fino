--!strict
-- fino: script
local host = require("@fino/host")
local json = require("@fino/json")

type Object = {[string]: unknown}
local ctx = host.arguments(...)
local tool = {
    name = "session_list",
    inputSchema = {
        type = "object",
        additionalProperties = false,
        properties = {
            n = {type = {"integer", "null"}},
            hours = {type = {"number", "null"}},
            here = {type = "boolean"},
            state = {type = "array", items = {
                type = "string",
                enum = {"exited", "taken", "waiting", "working", "idle", "cut-off", "at-rest"},
            }},
            exclude = {type = {"string", "null"}},
            prompt_chars = {type = {"integer", "null"}},
            files = {type = "boolean"},
            all = {type = "boolean"},
        },
    },
}

local function reply(request: Object): unknown
    local parameters = request.params :: Object
    if request.method == "initialize" then
        return {
            protocolVersion = parameters.protocolVersion,
            capabilities = {tools = {}},
            serverInfo = {name = "due-fixture", version = "0.1.0"},
        }
    elseif request.method == "tools/list" then
        return {tools = {tool}}
    elseif request.method == "tools/call" then
        assert(parameters.name == "session_list", "expected session_list")
        local args = parameters.arguments :: Object
        assert(args.exclude == nil and args.hours == nil and args.all == nil and args.files == nil, "unexpected option")
        local rows: {unknown} = json.array()
        if args.n == nil then
            assert(json.encode(args.state) == "[]", "expected an empty JSON array")
        else
            assert(args.here == true and args.n == 3 and args.prompt_chars == 1, "incorrect filters")
            assert(json.encode(args.state) == '["at-rest","idle","waiting","working"]', "incorrect state filter")
            table.insert(rows, {session_id = "fixture-one", state = "at-rest", provider = "claude"})
            table.insert(rows, {session_id = "fixture-two", state = "idle", provider = json.null})
        end
        return {content = json.array(), structuredContent = {outcome = "ok", sessions = rows}}
    end
    error("unexpected method: " .. tostring(request.method))
end

while true do
    local line = ctx.io["read-line"]()
    if line == nil then break end
    local request = json.decode(line) :: Object
    if request.id ~= nil then
        ctx.io["write-line"](json.encode({jsonrpc = "2.0", id = request.id, result = reply(request)}))
    end
end
