--!strict
local sort = require("@fino/array-sort")

local function map<T, U>(f: (T) -> U, values: {T}): {U}
    if type(values) ~= "table" then
        error("array.map second argument must be a table, got " .. type(values), 2)
    end
    local result: {U} = table.create(rawlen(values))
    for index = 1, rawlen(values) do
        local value = f(values[index])
        assert(value ~= nil, "array.map callback returned nil")
        table.insert(result, value)
    end
    return result
end

local function filter<T>(predicate: (T) -> unknown, values: {T}): {T}
    if type(values) ~= "table" then
        error("array.filter second argument must be a table, got " .. type(values), 2)
    end
    local result: {T} = {}
    for index = 1, rawlen(values) do
        local value = values[index]
        if predicate(value) then
            table.insert(result, value)
        end
    end
    return result
end

local function groupBy<T, K>(keyFor: (T) -> K, values: {T}): {[K]: {T}}
    if type(values) ~= "table" then
        error("array.group_by second argument must be a table, got " .. type(values), 2)
    end
    local groups: {[K]: {T}} = {}
    for index = 1, rawlen(values) do
        local value = values[index]
        local key = keyFor(value)
        assert(key ~= nil, "array.group_by callback returned nil")
        local group = groups[key]
        if group then
            table.insert(group, value)
        else
            groups[key] = {value}
        end
    end
    return groups
end

return {map = map, filter = filter, group_by = groupBy, sort = sort}
