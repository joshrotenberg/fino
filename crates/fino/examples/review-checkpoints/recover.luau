--!strict
local fs = require("@fino/fs-types")
local io = require("@fino/io-types")
local json = require("@fino/json")
local checkpoint = require("./checkpoint")

type Context = fs.Context & fs.MetadataContext & io.OutputContext

local function main(ctx: Context, argv: {string})
    assert(#argv == 1, "expected CHECKPOINT")
    local report = checkpoint.read(ctx, argv[1])
    assert(report ~= nil, "review checkpoint does not exist")
    ctx.io["write-line"](json.encode(report))
end

return {main = main}
