local serde = require("@lune/serde")
local workload = require("./yaml-workload")

print(workload(function(text) return serde.decode("yaml", text) end, nil, true, "Line: 2, Column: 10"))
