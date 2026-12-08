--!strict
-- fino: script
local host = require("@fino/host")
local fs = require("@fino/fs")
local summary = require("./main.clj")
local ctx, argv = host.arguments(...)

assert(#argv == 2, "Usage: fino SCRIPT DIRECTORY PATTERN")
return summary["print-report"](ctx, fs.glob(ctx, argv[1], argv[2]))
