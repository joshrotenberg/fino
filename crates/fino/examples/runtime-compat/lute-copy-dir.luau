--!strict
local fs = require("@std/fs")
local process = require("@std/process")
local args = process.args
local ok = pcall(fs.copy, args[2], args[3])
print(if ok then "ok" else "error")
