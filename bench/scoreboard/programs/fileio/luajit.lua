-- Write a 100 MiB string to PATH, then read it back; time each call.
-- os.clock is CPU time in LuaJIT, so wall time comes from clock_gettime.
local ffi = require("ffi")
ffi.cdef("typedef struct { long sec; long nsec; } scoreboard_timespec; int clock_gettime(int, scoreboard_timespec *);")
local spec = ffi.new("scoreboard_timespec")
local function now()
    ffi.C.clock_gettime(1, spec) -- CLOCK_MONOTONIC
    return tonumber(spec.sec) + tonumber(spec.nsec) / 1e9
end
local path = arg[1]

local data = string.rep(string.rep("0123456789abcdef", 64), 102400)
local started = now()
local out = assert(io.open(path, "wb"))
assert(out:write(data))
out:close()
local written = now()
local input = assert(io.open(path, "rb"))
local back = input:read("*a")
input:close()
local finished = now()
print(string.format("bytes=%d same=%s write_seconds=%.6f read_seconds=%.6f", #back, tostring(back == data), written - started, finished - written))
