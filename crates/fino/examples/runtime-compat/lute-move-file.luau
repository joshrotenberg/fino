--!strict
local fs = require("@std/fs")
local rawFs = require("@lute/fs")

assert((fs :: any).move == nil and (fs :: any).rename == nil)
assert((rawFs :: any).move == nil and (rawFs :: any).rename == nil)
print("move and rename unavailable")
