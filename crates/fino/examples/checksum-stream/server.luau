--!strict
-- fino: script
local hash = require("@fino/hash")
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local toml = require("@fino/toml")
local sample = require("./sample")

local ctx, args = host.arguments(...)
local config = toml.decode(ctx.fs.read(assert(args[1], "pass the service TOML path")))
local readBounded = assert(ctx.fs.read_bounded, "checksum service requires ctx.fs.read_bounded")
local file = config.file
assert(type(file) == "string" and #file > 0, "config.file must name a file")

local function readSample(path: string): sample.Sample
    local contents = readBounded(path, 16 * 1024 * 1024)
    return {bytes = #contents, sha256 = hash.sha256(contents)}
end

local function trySample(path: string): sample.Sample?
    local ok, row = pcall(readSample, path)
    if ok then
        return row
    end
    -- The host clock rethrows an active interruption or deadline before we
    -- treat a file or digest failure as temporary unavailability.
    ctx.task.now()
    return nil
end

local function serve(scope: task.Scope, listener: http.Server, path: string)
    local exchange = listener.accept()
    local target = exchange.target
    -- Lune sends absolute-form requests. Accept the listener's own origin.
    if target:sub(1, #listener.url + 1) == listener.url .. "/" then
        target = target:sub(#listener.url + 1)
    end
    local found = exchange.method == "GET" and (target == "/watch" or target == "/snapshot")
    local row = if found then trySample(path) else nil
    local status = if not found then 404 elseif row == nil then 503 else 200
    local headers = if row then {{name = "Content-Type", value = "text/event-stream"}} else nil
    local ok, writer = pcall(exchange.respond, status, headers)
    if not ok then
        -- A peer can disconnect while its request waits behind a watch.
        if string.find(tostring(writer), "@fino/http: closed: HTTP peer disconnected before the response", 1, true) then
            ctx.io["write-line"]("peer disconnected before response")
            return
        end
        error(writer, 0)
    end
    while row do
        if not writer.write("event: checksum\ndata: " .. json.encode(row) .. "\n\n") or target == "/snapshot" then
            break
        end
        scope.wait(0.1)
        row = trySample(path)
    end
    writer.close()
end

task.scope(ctx, function(scope)
    local listener = http.listen(ctx, scope)
    ctx.io["write-line"](listener.url)
    while true do
        serve(scope, listener, file)
    end
end)
