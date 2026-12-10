--!strict
local rows = require("./rows")
local lineTotal = require("./main")

local function refreshBatch(batch: rows.Rows)
    for _, row in batch do
        lineTotal.refresh(row)
    end
end

return {refresh = lineTotal.refresh, ["refresh-batch"] = refreshBatch}
