--!strict
-- fino: script
-- List names from the environment provider, optionally restricted to a prefix.
local env = require("@fino/env")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)
local prefix = argv[1]

for _, name in env.names(ctx) do
    if prefix == nil or string.sub(name, 1, #prefix) == prefix then
        print(name)
    end
end
