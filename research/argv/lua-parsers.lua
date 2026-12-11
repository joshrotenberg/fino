-- Run from the repository root with Lua. Use both implementations at the pinned revision.
local argparse = assert(loadfile("vendor/argparse/argparse.lua"))()
package.preload["fino._argparse"] = function() return argparse end
local wrapper = assert(loadfile("lua/fino/cli.lua"))()
local parse = assert(loadfile("research/argv/legacy-examples.lua"))()
print(parse(argparse, wrapper, arg[1], arg[2], {table.unpack(arg, 3)}))
