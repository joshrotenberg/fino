--!strict
local host = require("@fino/host")
local io = require("@fino/io")
local function display(ctx: host.Context, args: host.Args)
    for i, value in args do
        io["write-line"](ctx, string.format("%d %q", i, value))
    end
end
return {main = display, tasks = {echo = display}}
