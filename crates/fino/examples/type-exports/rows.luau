--!strict
local array = require("@fino/array")

export type Row = {price: number, quantity: number}

local function totals(rows: {Row}): {number}
    return array.map(function(row: Row)
        if row.quantity < 0 then
            error("quantity must be non-negative")
        end
        return row.price * row.quantity
    end, rows)
end

return {totals = totals}
