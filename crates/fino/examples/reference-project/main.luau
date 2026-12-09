--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local lines = require("./src/lines")
local ctx, argv = host.arguments(...)
local path = argv[1] or "sample.txt"

io["write-line"](ctx, ("%s: %d lines"):format(path, lines.count(ctx.fs.read(path))))
