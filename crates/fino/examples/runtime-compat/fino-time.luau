--!strict
-- fino: script
local time = require("@fino/time")
local workload = require("./time-workload")
local result = workload(time.parse_rfc3339, time.format_rfc3339, "Z", "1969-12-31T23:59:59.999Z")
assert(time.parse_rfc3339(time.format_rfc3339(-1)) == -1)
assert(not pcall(time.parse_rfc3339, "1970-01-01T00:00:00.0001Z"))
print(result)
return result
