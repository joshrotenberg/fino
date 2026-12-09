--!strict
local records = require("./declarations-module")

local function total(rows: records.Rows): number
    local sum = 0
    for _, row in ipairs(rows) do
        sum += records.total(row)
    end
    return sum
end

return { total = total }
