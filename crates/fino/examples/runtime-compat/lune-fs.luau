--!strict
-- fino: script
local fs = require("@lune/fs")
local host = require("@fino/host")
local _, args = host.arguments(...)

local text: string = fs.readFile(args[1])
local names: {string} = fs.readDir(args[2])
table.sort(names)
print(text .. ":" .. table.concat(names, ","))
