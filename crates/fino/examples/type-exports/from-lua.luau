--!strict
local legacy = require("./legacy-row.lua")
local report = require("./rows")

local function checkedRow(value: unknown): report.Row
    assert(type(value) == "table", "row must be a table")
    local fields = value :: {[string]: unknown}
    local price, quantity = rawget(fields, "price"), rawget(fields, "quantity")
    assert(type(price) == "number", "row.price must be a number")
    assert(type(quantity) == "number", "row.quantity must be a number")
    return {price = price, quantity = quantity}
end

return {main = function(_ctx: unknown, argv: {string})
    local totals = report.totals({checkedRow(legacy(argv[1] or "good"))})
    print(totals[1])
end}
