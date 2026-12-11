--!strict
for _, name in {"@std/time", "@lute/time"} do
    local loaded, time = pcall(require, name)
    assert(loaded, tostring(time))
    assert(type(time.now) == "function" and type(time.since) == "function")
    assert(type(time.duration) == "table")
    assert(time.parse_rfc3339 == nil and time.format_rfc3339 == nil and time.fromRfc3339 == nil)
end
local missing: {[string]: string} = {
    ["@std/datetime"] = 'could not resolve child component "datetime"',
    ["@lute/datetime"] = 'could not resolve child component "datetime"',
    ["@lune/datetime"] = '@lune is not a valid alias',
}
for name, reason in missing do
    local loaded, err = pcall(require, name)
    assert(not loaded and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("elapsed time and durations available, timestamp conversion unavailable in probed modules")
