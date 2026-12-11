local serde = require("@lune/serde")
local workload = require("./hash-workload")
print(workload(function(bytes) return serde.hash("sha256", bytes) end))
