#!/usr/bin/env fino
--!strict
local tool = require("@playground/file-summary")
local ctx, argv: {string} = ...
assert(#argv == 2, "expected DIRECTORY FILENAME")
local row = tool.summarize(ctx, argv[1], {file = argv[2]})
return string.format("%s\t%d\t%d\t%d", row.file, row.bytes, row.lines, row.words)
