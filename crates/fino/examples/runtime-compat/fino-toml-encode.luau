--!strict
-- fino: script
local toml = require("@fino/toml")
local workload = require("./toml-encode-workload")

local result = workload(toml.encode, toml.decode)
local text = toml.encode({
    day = toml.datetime("1979-05-27"),
    label = "1979-05-27",
    tags = toml.array(),
    options = {},
})
local config = toml.decode(text)
assert(config.day == "1979-05-27" and config.label == "1979-05-27")
assert(string.find(text, "day = 1979-05-27", 1, true) ~= nil)
assert(string.find(text, "tags = []", 1, true) ~= nil and string.find(text, "options = {}", 1, true) ~= nil)
print(result)
return result
