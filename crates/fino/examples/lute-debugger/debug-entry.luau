--!strict
local fs = require("@std/fs")
local lines = require("./src/lines")

local path = "sample.txt"
local count = lines.count(fs.readFileToString(path))
print(("%s: %d lines"):format(path, count))
