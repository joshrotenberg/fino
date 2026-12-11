--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local workload = require("./http-redirect-workload")
local ctx, args = host.arguments(...)
local url = args[1]

task.with_timeout(ctx, 5, function()
    task.scope(ctx, function(scope)
        workload(function(path)
            local response = http.request(ctx, scope, url .. path, {max_redirects = 2})
            local chunks: {string} = {}
            while true do
                local chunk = response.read()
                if chunk == nil then
                    break
                end
                table.insert(chunks, chunk)
            end
            return response.status, table.concat(chunks)
        end)
    end)
end)
