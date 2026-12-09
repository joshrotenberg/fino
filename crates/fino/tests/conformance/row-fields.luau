--!strict
export type Row = {
    price: number,
    quantity: number,
    ["item-name"]: string,
    active: boolean,
    note: string?,
}

local function read(row: Row): Row
    return {
        price = row.price,
        quantity = row.quantity,
        ["item-name"] = row["item-name"],
        active = row.active,
        note = row.note,
    }
end

return { read = read }
