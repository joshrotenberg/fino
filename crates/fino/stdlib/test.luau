--!strict

type Fields = {[unknown]: unknown}
type Seen = {[Fields]: {[Fields]: boolean}}

-- The most bytes of one value, or of a path, that a message shows.
local LIMIT = 160

local function quote(text: string): string
    return (string.gsub(string.format("%q", text), "\\\n", "\\n"))
end

-- Shows a long string from a little before `from`, the first byte that differs.
local function display(value: unknown, from: number): string
    if type(value) ~= "string" then
        local text = tostring(value)
        return if #text > LIMIT then string.sub(text, 1, LIMIT) .. "..." else text
    end
    if #value <= LIMIT then
        return quote(value)
    end
    local first = math.max(1, math.min(from - 20, #value - LIMIT + 1))
    local last = first + LIMIT - 1
    return (if first > 1 then "..." else "") .. quote(string.sub(value, first, last))
        .. (if last < #value then "..." else "")
end

local function has_metatable(value: unknown): boolean
    return getmetatable(value :: any) ~= nil
end

local function kind(value: unknown): string
    return if type(value) == "table" and has_metatable(value) then "table with a metatable" else typeof(value)
end

local function first_difference(left: string, right: string): number
    local low, high = 1, math.min(#left, #right) + 1
    while low < high do
        local middle = (low + high) // 2
        if string.sub(left, low, middle) == string.sub(right, low, middle) then
            low = middle + 1
        else
            high = middle
        end
    end
    return low
end

local function child(path: string, key: unknown): string
    if type(key) == "string" and #key <= LIMIT and string.find(key, "^[%a_][%w_]*$") then
        return `{path}.{key}`
    end
    return `{path}[{display(key, 1)}]`
end

local function mismatch(path: string, actual: unknown, expected: unknown): string
    local from = 1
    local note = ""
    if type(actual) == "string" and type(expected) == "string" and math.max(#actual, #expected) > LIMIT then
        from = first_difference(actual, expected)
        note = `, first difference at byte {from}`
    end
    if #path > LIMIT then
        path = "..." .. string.sub(path, -LIMIT)
    end
    return ("%sexpected %s (%s), got %s (%s)%s"):format(
        if path == "" then "" else path .. ": ",
        display(expected, from), kind(expected), display(actual, from), kind(actual), note
    )
end

local function rank(key: unknown): number
    return if type(key) == "number" then 1 elseif type(key) == "string" then 2 else 3
end

-- Numbers, then strings, then the rest, so equal contents report the same first difference.
local function before(left: unknown, right: unknown): boolean
    if type(left) == "number" and type(right) == "number" then
        return left < right
    elseif type(left) == "string" and type(right) == "string" then
        return left < right
    end
    return rank(left) < rank(right)
end

-- Returns a message for the first difference, or nil when the values are equal.
local function difference(path: string, actual: unknown, expected: unknown, seen: Seen): string?
    if actual == expected then
        return nil
    end
    if type(actual) == "buffer" and type(expected) == "buffer" then
        local left, right = buffer.tostring(actual), buffer.tostring(expected)
        if left == right then
            return nil
        end
        local at = first_difference(left, right) - 1
        local function byte(bytes: buffer): string
            return if at < buffer.len(bytes) then tostring(buffer.readu8(bytes, at)) else "the end"
        end
        return ("%s, first difference at offset %d: expected %s, got %s"):format(
            mismatch(path, actual, expected), at, byte(expected), byte(actual)
        )
    end
    if type(actual) ~= "table" or type(expected) ~= "table" or has_metatable(actual) or has_metatable(expected) then
        return mismatch(path, actual, expected)
    end

    local left, right = actual :: Fields, expected :: Fields
    -- A pair in progress (a cycle) or already found equal needs no second visit.
    local compared = seen[left] or {}
    if compared[right] then
        return nil
    end
    compared[right] = true
    seen[left] = compared

    local size = math.max(#left, #right)
    for index = 1, size do
        if left[index] ~= right[index] then
            local found = difference(child(path, index), left[index], right[index], seen)
            if found ~= nil then
                return found
            end
        end
    end
    local keys: {unknown} = {}
    for key, value in left do
        if value ~= right[key] then
            table.insert(keys, key)
        end
    end
    for key in right do
        if left[key] == nil then
            table.insert(keys, key)
        end
    end
    table.sort(keys, before)
    for _, key in keys do
        local found = difference(child(path, key), left[key], right[key], seen)
        if found ~= nil then
            return found
        end
    end
    return nil
end

local function equal(actual: unknown, expected: unknown)
    local found = difference("", actual, expected, {})
    if found ~= nil then
        error(found, 2)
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
