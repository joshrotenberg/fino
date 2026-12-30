--!strict

local function sort<T>(before: (T, T) -> boolean, values: {T}): {T}
    if type(values) ~= "table" then
        error("array.sort second argument must be a table, got " .. type(values), 2)
    end
    local result: {T} = {}
    table.move(values, 1, rawlen(values), 1, result)
    table.sort(result, before)
    return result
end

return sort
