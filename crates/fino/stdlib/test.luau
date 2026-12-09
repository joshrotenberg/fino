--!strict

local function display(value: unknown): string
    if type(value) == "string" then
        return string.format("%q", value)
    end
    return tostring(value)
end

local function equal(actual: unknown, expected: unknown)
    if actual ~= expected then
        error(("expected %s (%s), got %s (%s)"):format(
            display(expected), typeof(expected), display(actual), typeof(actual)
        ), 2)
    end
end

local function throws(callback: () -> (), fragment: string?)
    local ok, failure = pcall(callback)
    if ok then
        error("expected an error", 2)
    end
    if fragment ~= nil and string.find(tostring(failure), fragment, 1, true) == nil then
        error(("expected an error containing %q, got %s"):format(fragment, tostring(failure)), 2)
    end
end

return {equal = equal, throws = throws}
