#!/usr/bin/env fino
--!strict
local summary = require("./summary-cli")
local ctx, argv: {string} = ...
assert(#argv == 2, "expected DIRECTORY FILENAME")
return summary.run(ctx, argv[1], {file = argv[2]})
