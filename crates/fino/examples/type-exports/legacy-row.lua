return function(case)
    if case == "bad-price" then
        return { price = "3", quantity = 4 }
    elseif case == "missing-quantity" then
        return { price = 3 }
    elseif case == "not-a-table" then
        return false
    elseif case == "virtual-price" then
        return setmetatable({ quantity = 4 }, { __index = { price = 3 } })
    end
    return { price = 3, quantity = 4 }
end
