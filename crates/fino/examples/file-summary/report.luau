--!strict
-- fino: script
local host = require("@fino/host")
local fs = require("@fino/fs")
local summary = require("./main.luau")
local ctx, argv = host.arguments(...)

local csv = #argv == 3 and argv[1] == "--csv"
assert(csv or #argv == 2, "Usage: fino SCRIPT [--csv] DIRECTORY PATTERN")
local first = if csv then 2 else 1
local files = fs.glob(ctx, argv[first], argv[first + 1])
if csv then
    return summary["write-csv"](ctx, files)
end
return summary["print-report"](ctx, files)
