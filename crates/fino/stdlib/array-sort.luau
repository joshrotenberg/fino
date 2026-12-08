--!strict

local function sort<T>(before: (T, T) -> boolean, values: {T}): {T}
    local result: {T} = {}
    table.move(values, 1, rawlen(values), 1, result)
    table.sort(result, before)
    return result
end

return sort
