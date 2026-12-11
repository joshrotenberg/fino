local serde = require("@lune/serde")
local workload = require("./toml-workload")

print(workload(function(text)
    return serde.decode("toml", text)
end, "table"))
