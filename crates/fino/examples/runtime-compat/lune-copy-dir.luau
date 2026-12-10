--!strict
local fs = require("@lune/fs")
local process = require("@lune/process")
local args = process.args
local ok = pcall(fs.copy, args[1], args[2], args[3] == "overwrite")
print(if ok then "ok" else "error")
