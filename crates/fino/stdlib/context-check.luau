--!strict
-- The first-argument check shared by the standard modules that take the
-- script context. It is not part of the public API.

-- Raise an error at the caller of module function `name` unless `ctx` supplies
-- `capability`. Pass `optional` where a host can leave the capability out. The
-- module then reports a context without it.
local function check(ctx: unknown, capability: string, name: string, optional: boolean?)
    local kind = type(ctx)
    local found = kind
    if kind == "table" or kind == "userdata" then
        local value = ctx :: any
        if value[capability] ~= nil then
            return
        end
        if kind == "table" and rawget(value, "resource_owner") ~= nil then
            found = "a task scope"
        elseif optional then
            return
        else
            -- A host can also leave out a capability, so the context itself may be right.
            error(`{name}: the first argument has no '{capability}'. Pass the script context (ctx). If you did, this host does not provide '{capability}'.`, 3)
        end
    end
    error(`{name}: the first argument must be the script context (ctx), got {found}`, 3)
end

return {check = check}
