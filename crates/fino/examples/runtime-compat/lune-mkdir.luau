local fs = require("@lune/fs")
local workload = require("./mkdir-workload")

print(workload(".", function(path)
    fs.writeDir(path)
end))
