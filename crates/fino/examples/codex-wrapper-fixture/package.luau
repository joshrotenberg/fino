--!strict
local factories = require("./modules")

local function load(bindings: {[string]: any}): (string) -> any
    local modules: {[string]: any} = factories
    local active: {[string]: boolean} = {}
    local cached: {[string]: any} = {}
    local function import(name: string): any
        if bindings[name] ~= nil then
            return bindings[name]
        end
        if cached[name] ~= nil then
            return cached[name]
        end
        local factory = modules[name]
        assert(factory ~= nil, "unmapped wrapper dependency: " .. name)
        assert(not active[name], "circular wrapper dependency: " .. name)
        active[name] = true
        local ok, value = pcall(factory, import, name)
        active[name] = nil
        if not ok then
            error(value, 0)
        end
        assert(value ~= nil, "wrapper dependency returned nil: " .. name)
        cached[name] = value
        return value
    end
    return import
end

return {load = load}
