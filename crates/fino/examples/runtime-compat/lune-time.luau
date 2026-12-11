local datetime = require("@lune/datetime")
local workload = require("./time-workload")
local function parse(text)
    return datetime.fromRfc3339(text).unixTimestampMillis
end
local function format(millis)
    return datetime.fromUnixTimestamp(millis / 1000):toRfc3339()
end
assert(parse("1970-01-01T00:00:00.0001Z") == 0)
print(workload(parse, format, "+00:00", "1970-01-01T00:00:00+00:00"))
