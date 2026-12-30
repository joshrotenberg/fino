-- Write a 100 MiB string to PATH, then read it back; time each call.
local fs = require("@std/fs")
local process = require("@lute/process")
local path = process.args[2]

local data = string.rep(string.rep("0123456789abcdef", 64), 102400)
local started = os.clock()
fs.writeStringToFile(path, data)
local written = os.clock()
local back = fs.readFileToString(path)
local finished = os.clock()
print(string.format("bytes=%d same=%s write_seconds=%.6f read_seconds=%.6f", #back, tostring(back == data), written - started, finished - written))
