#!/usr/bin/env fino
--!strict
local host = require("@fino/host")
local summary = require("./main.luau")
local ctx, argv = host.arguments(...)

assert(#argv == 1, "expected FILE")
return summary.report(ctx, argv).format()
