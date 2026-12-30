-- Write a 100 MiB string to PATH, then read it back; time each call.
local env = require("@std/env")
local fs = require("@std/fs")
local path = env.args[1]

local data = string.rep(string.rep("0123456789abcdef", 64), 102400)
local started = os.clock()
fs.writefile(path, data)
local written = os.clock()
local back = fs.readfile(path)
local finished = os.clock()
print(string.format("bytes=%d same=%s write_seconds=%.6f read_seconds=%.6f", #back, tostring(back == data), written - started, finished - written))
