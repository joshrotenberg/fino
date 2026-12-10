local fs = require("@lune/fs")
local serde = require("@lune/serde")

local hasPath = pcall(require, "@lune/path")
local direct = fs.readFile("path-compat.txt")
local dotted = fs.readFile("existing/../path-compat.txt")
local missing = pcall(fs.readFile, "missing/../path-compat.txt")
print(serde.encode("json", {hasPath = hasPath, direct = direct, dotted = dotted, missing = missing}))
