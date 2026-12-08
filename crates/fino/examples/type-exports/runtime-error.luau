--!strict
local report = require("./rows")

local function mapRow(row: report.Row)
    local totals = report.totals({ row })
    return totals[1]
end

return {
    main = function()
        mapRow({ price = 3, quantity = -1 })
    end,
}
