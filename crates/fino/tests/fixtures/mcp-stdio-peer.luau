--!nocheck
-- fino: script
local json = require("@fino/json")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = ...
local marker = argv[1]
local pending
local pendingToken
local bound

local function send(message)
    message.jsonrpc = "2.0"
    io.write_line(ctx, json.encode(message))
end

while true do
    local line = io.read_line(ctx)
    if line == nil then
        break
    end
    local message = json.decode(line)
    local id, method = message.id, message.method
    if method == "initialize" then
        send({id = id, result = {
            protocolVersion = message.params.protocolVersion,
            capabilities = {tools = {}},
            serverInfo = {name = "fino-test-peer", version = "1"},
        }})
    elseif method == "tools/list" and bound ~= nil then
        local tools = `[\{"name":"bound","inputSchema":\{"type":"object","enum":[{bound}]}}]`
        io.write_line(ctx, `\{"jsonrpc":"2.0","id":{id},"result":\{"tools":{tools}}}`)
    elseif method == "tools/list" then
        send({id = id, result = {tools = {{
            name = "progress",
            inputSchema = {type = "object"},
        }}}})
    elseif method == "tools/call" then
        local name = message.params.name
        if name == "progress" then
            send({method = "notifications/progress", params = {
                progressToken = message.params._meta.progressToken,
                progress = 1,
                total = 2,
                message = "waiting for callback",
            }})
            task.scope(ctx, function(scope)
                while ctx.fs.metadata(marker) == nil do
                    scope.wait(0.005)
                end
            end)
        elseif name == "pending" then
            pending = id
            pendingToken = (message.params._meta or {}).progressToken
            ctx.fs.write(marker .. ".pending", tostring(id))
            continue
        elseif name == "burst" then
            for index = 1, 80 do
                send({method = "notifications/progress", params = {
                    progressToken = message.params._meta.progressToken,
                    progress = index,
                    message = "burst",
                }})
            end
        elseif name == "invalid" then
            send({id = id, error = {code = -32602, message = "bad arguments"}})
            continue
        elseif name == "number" then
            bound = message.params.arguments.text
            local result = `\{"content":[],"structuredContent":\{"value":{message.params.arguments.text}}}`
            io.write_line(ctx, `\{"jsonrpc":"2.0","id":{id},"result":{result}}`)
            continue
        elseif name == "bad_shape" then
            send({id = id, result = {content = json.array(), structuredContent = {1, 2}}})
            continue
        end
        send({id = id, result = {
            content = {{type = "text", text = "42"}},
            structuredContent = {value = 42},
        }})
    elseif method == "notifications/cancelled" then
        assert(pending ~= nil and message.params.requestId == pending)
        ctx.fs.write(marker .. ".cancelled", tostring(pending))
        if pendingToken ~= nil then
            send({method = "notifications/progress", params = {
                progressToken = pendingToken,
                progress = 1,
                message = "expired request",
            }})
        end
        pending = nil
    end
end
