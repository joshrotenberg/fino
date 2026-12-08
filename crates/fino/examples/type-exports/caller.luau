--!strict
local report = require("./rows")

local row: report.Row = { price = 3, quantity = 4 }
local totals = report.totals({ row, { price = 7, quantity = 2 } })
local first: number = totals[1]

return {
    main = function()
        assert(totals[1] == 12 and totals[2] == 14)
        print(tostring(first) .. ", " .. tostring(totals[2]))
    end,
}
