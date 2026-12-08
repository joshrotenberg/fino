--!strict
export type Row = {label: string, price: number, quantity: number, total: number}
export type Rows = {Row}
local function discount(percent: number, row: Row): Row
    row.total = row.price * row.quantity * (100 - percent) / 100
    return row
end

return {discount = discount}
