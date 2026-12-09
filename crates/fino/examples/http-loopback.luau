--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, args = host.arguments(...)

local function readExact(response: http.Response, size: number): string
    local chunks: {string} = {}
    local remaining = size
    while remaining > 0 do
        local chunk = assert(response.read(remaining), "response ended early")
        table.insert(chunks, chunk)
        remaining -= #chunk
    end
    return table.concat(chunks)
end

local function readBody(response: http.Response): string
    local chunks: {string} = {}
    local part = response.read(2048)
    while part ~= nil do
        assert(#part <= 2048)
        table.insert(chunks, part)
        part = response.read(2048)
    end
    return table.concat(chunks)
end

local function loopback()
    local result = task.with_timeout(ctx, 5, function()
        return task.scope(ctx, function(scope)
            local server = http.listen(ctx, scope)
            local acknowledged = false
            local binary = string.rep(string.char(0, 255, 10), 70000)
            scope.spawn(function()
                local exchange = server.accept()
                assert(exchange.method == "POST" and exchange.target == "/summary?format=bytes")
                assert(exchange.body == string.char(255, 0))
                local seen = false
                for _, header in exchange.headers do
                    if header.name == "x-fixture" and header.value == "loopback" then
                        seen = true
                    end
                end
                assert(seen)
                local writer = exchange.respond(201, {
                    {name = "x-part", value = "one"}, {name = "x-part", value = "two"},
                })
                assert(writer.write("first"))
                while not acknowledged do
                    scope.wait(0.01)
                end
                assert(writer.write(binary))
                writer.close()
            end)
            local response = http.request(ctx, scope, server.url .. "/summary?format=bytes", {
                method = "POST",
                headers = {{name = "x-fixture", value = "loopback"}},
                body = string.char(255, 0),
            })
            assert(response.status == 201)
            local values: {string} = {}
            for _, header in response.headers do
                if header.name == "x-part" then
                    table.insert(values, header.value)
                end
            end
            assert(table.concat(values, ",") == "one,two")
            assert(readExact(response, 5) == "first")
            acknowledged = true
            assert(readBody(response) == binary)
            response.close()
            server.close()
            local open, failure = pcall(server.accept)
            assert(not open and string.find(tostring(failure), "server is closed", 1, true))
        end)
    end)
    assert(result == "completed")
    print("loopback streamed typed binary data")
end

-- The integration tests supply an independent server that holds its end of
-- each stalled response open until it observes the client disconnect.
local function verifyPeer(url: string)
    local ok, failure = pcall(function()
        return task.with_timeout(ctx, 0.8, function()
            return task.scope(ctx, function(scope)
                local response = http.request(ctx, scope, url .. "/deadline")
                assert(readExact(response, 5) == "first")
                assert(response.read() == nil)
                error("deadline response closed from the peer")
            end)
        end)
    end)
    assert(not ok and string.find(tostring(failure), "evaluation deadline exceeded", 1, true), tostring(failure))
    print("deadline settled")

    local cancelled = task.with_timeout(ctx, 5, function()
        return task.scope(ctx, function(scope)
            local response = http.request(ctx, scope, url .. "/cancel")
            assert(readExact(response, 5) == "first")
            scope.delay(0.02, function()
                assert(scope.cancel())
            end)
            response.read()
            error("cancelled response resumed")
        end)
    end)
    assert(cancelled == "cancelled")
    print("scope cancellation settled")

    assert(task.with_timeout(ctx, 5, function()
        return task.scope(ctx, function(scope)
            local response = http.request(ctx, scope, url .. "?next=1")
            assert(response.status == 200 and readBody(response) == "next")
        end)
    end) == "completed")
    print("follow-up response completed")
end

loopback()
if args[1] ~= nil then
    verifyPeer(args[1])
end
