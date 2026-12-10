local fs = require("@lune/fs")
local process = require("@lune/process")
local workload = require("./rmdir-workload")

print(workload(".", process.args[1] == "links", function(path)
    fs.removeDir(path)
end))
