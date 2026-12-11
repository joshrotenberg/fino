--!strict
-- fino: script
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, args = host.arguments(...)

local payload = task.with_timeout(ctx, 4, function()
    local chunks: {string} = {}
    assert(task.scope(ctx, function(scope)
        local response = http.request(ctx, scope, assert(args[1]), {max_redirects = 1})
        assert(response.status == 200)
        while true do
            local chunk = response.read(3)
            if chunk == nil then
                break
            end
            table.insert(chunks, chunk)
        end
    end) == "completed")
    return table.concat(chunks)
end)

print(payload)
