--!strict
local host = require("@fino/host")
local io = require("@fino/io")

return {main = function(ctx: host.Context)
    io.write_line(ctx, "chain finished")
end}
