--!strict
local host = require("@fino/host")
local fixture = require("./exercise")

local function main(ctx: host.Context, args: host.Args)
    print(fixture.exercise(ctx, args))
end

return {main = main}
