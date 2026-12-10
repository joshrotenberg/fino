--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)
local ok, failure = pcall(fs.copy_dir, ctx, args[1], args[2])
print(if ok then "ok" else "error")
return ok, failure
