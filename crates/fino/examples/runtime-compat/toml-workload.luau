--!strict
type Document = {[string]: unknown}
type Decoder = (string) -> unknown

return function(decode: Decoder, dates: "string" | "table")
    local value = decode([=[
title = "nightly"
enabled = false
ratio = 1.5
limit = 9007199254740991
lower = -9007199254740991
[build]
labels = ["fast", "arm64"]
[[build.jobs]]
id = 41
[[build.jobs]]
id = 42
[calendar]
date = 1979-05-27
time = 07:32:00
local_time = 1979-05-27T07:32:00
offset = 1979-05-27 07:32:00.100-07:00
]=])
    assert(type(value) == "table")
    local doc = value :: Document
    assert(doc.title == "nightly" and doc.enabled == false and doc.ratio == 1.5)
    assert(doc.limit == 9007199254740991 and doc.lower == -9007199254740991)
    local build = doc.build :: {labels: {string}, jobs: {{id: number}}}
    assert(#build.labels == 2 and build.labels[1] == "fast" and build.labels[2] == "arm64")
    assert(#build.jobs == 2 and build.jobs[1].id == 41 and build.jobs[2].id == 42)
    local calendar = doc.calendar :: Document
    local function dateValue(value: unknown): unknown
        if dates == "table" then
            assert(type(value) == "table")
            return (value :: Document)["$__toml_private_datetime"]
        end
        return value
    end
    assert(dateValue(calendar.date) == "1979-05-27")
    assert(dateValue(calendar.time) == "07:32:00")
    assert(dateValue(calendar.local_time) == "1979-05-27T07:32:00")
    local offset = if dates == "string" then "1979-05-27 07:32:00.100-07:00" else "1979-05-27T07:32:00.1-07:00"
    assert(dateValue(calendar.offset) == offset)

    local valid, err = pcall(decode, 'root = 1\r\n"é" = ]')
    assert(not valid and string.find(tostring(err), "line 2, column 7", 1, true))
    local accepted, result = pcall(decode, "n = 9007199254740993")
    if accepted then
        assert(type(result) == "table" and (result :: Document).n == 9007199254740992)
        return "nested tables and arrays, located error, " .. dates .. " dates, rounded integer"
    end
    assert(string.find(tostring(result), "safe Luau range", 1, true) ~= nil)
    return "nested tables and arrays, located error, " .. dates .. " dates, rejected integer"
end
