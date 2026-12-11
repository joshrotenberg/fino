local serde = require("@lune/serde")
local workload = require("./toml-encode-workload")
local function encode(doc) return serde.encode("toml", doc) end
local function decode(text) return serde.decode("toml", text) end

local result = workload(encode, decode)
local day = decode("day = 1979-05-27").day
local text = encode({day = day, label = "1979-05-27", options = {}})
assert(decode(text).day["$__toml_private_datetime"] == "1979-05-27")
assert(decode(text).label == "1979-05-27" and string.find(text, "[options]", 1, true))
print(result)
