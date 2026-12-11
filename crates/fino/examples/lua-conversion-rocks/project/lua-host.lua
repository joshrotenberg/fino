-- fino: lua51
local luau_debug = debug

local function getinfo(subject)
    if type(subject) == "number" then
        local source, line = luau_debug.info(subject + 1, "sl")
        if source then return {source = source, currentline = line} end
    else
        local source, line = luau_debug.info(subject, "sl")
        if source then return {source = source, linedefined = line} end
    end
end

return {
    debug = {
        traceback = luau_debug.traceback,
        getmetatable = getmetatable,
        setmetatable = setmetatable,
        getinfo = getinfo,
    },
    io = {type = function() return nil end},
    package = {config = "/\n;\n?\n!\n-\n"},
}
