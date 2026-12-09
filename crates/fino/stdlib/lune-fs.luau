--!strict
-- Static signatures for the host-granted native compatibility module.
local function readFile(_path: string): string
    error("native filesystem module")
end

local function readDir(_path: string): {string}
    error("native filesystem module")
end

return {readFile = readFile, readDir = readDir}
