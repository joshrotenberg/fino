--!strict
local net = require("@lune/net")
local args = require("@lune/process").args
local port = assert(tonumber(args[1]))
local cases: {{name: string, ttl: any}} = {
    {name = "omitted"},
    {name = "0", ttl = 0},
    {name = "1", ttl = 1},
    {name = "64", ttl = 64},
    {name = "255", ttl = 255},
    {name = "256", ttl = 256},
    {name = "u32_max", ttl = 4294967295},
    {name = "negative", ttl = -1},
    {name = "fraction", ttl = 1.5},
    {name = "numeric_string", ttl = "42"},
    {name = "boolean", ttl = true},
    {name = "nan", ttl = 0 / 0},
    {name = "infinity", ttl = math.huge},
}
for _, case in cases do
    local ok, result = pcall(net.tcp.connect, args[2], port, {ttl = case.ttl})
    if ok then
        result:close()
    end
    print(case.name .. " " .. (if ok then "accepted" else "rejected"))
end
