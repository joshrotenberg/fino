local serde = require("@lune/serde")
local workload = require("./gzip-workload")
print(workload(function(bytes) return serde.compress("gzip", bytes) end,
    function(bytes) return serde.decompress("gzip", bytes) end, false))
