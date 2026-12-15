--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local workload = require("./http-workload")
local ctx, args = host.arguments(...)
local url = workload.responseUrl(args[1])

task.with_timeout(ctx, 5, function()
    task.scope(ctx, function(scope)
        local short = http.request(ctx, scope, url .. "/truncated", {method = "GET"})
        assert(short.status == 202)
        local expected = "http\0\255"
        local prefix = ""
        while #prefix < #expected do
            local chunk = assert(short.read(#expected - #prefix), "short response ended before the prefix")
            assert(#chunk > 0)
            prefix ..= chunk
        end
        assert(prefix == expected, "unexpected prefix in truncated response")
        assert(not pcall(short.read, 1), "accepted truncated response")

        local response: http.Response = http.request(ctx, scope, url, {method = "GET"})
        local parts: {string} = {}
        for _, header in ipairs(response.headers) do
            if header.name == "x-part" then
                table.insert(parts, header.value)
            end
        end
        local chunks: {string} = {}
        while true do
            local chunk = response.read(3)
            if chunk == nil then
                break
            end
            assert(#chunk > 0 and #chunk <= 3)
            table.insert(chunks, chunk)
        end
        workload.response(response.status, table.concat(chunks), parts)
    end)
end)
