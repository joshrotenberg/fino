--!strict
local types = require("@fino/env-types")
local check = require("@fino/context-check").check

local function get(ctx: types.Context, name: string): string?
    check(ctx, "env", "env.get")
    return ctx.env.get(name)
end

local function names(ctx: types.Context): {string}
    check(ctx, "env", "env.names")
    local enumerate = ctx.env.names
    if type(enumerate) ~= "function" then
        error("env.names: this host does not provide environment name enumeration", 2)
    end

    local provided = enumerate()
    local invalidSequence = "env.names: host enumerator must return a dense sequence of names"
    if type(provided) ~= "table" then
        error(invalidSequence, 2)
    end
    local length = rawlen(provided)
    local result: {string} = {}
    for index, name in next, provided do
        if type(index) ~= "number" or index < 1 or index > length or index % 1 ~= 0 then
            error(invalidSequence, 2)
        end
        if type(name) ~= "string" or name == "" or not utf8.len(name) or name:find("[=%z]") then
            error("env.names: environment contains an invalid lookup name", 2)
        end
        table.insert(result, name)
    end
    if #result ~= length then
        error(invalidSequence, 2)
    end
    table.sort(result)
    return result
end

return {get = get, names = names}
