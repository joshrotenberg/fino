--!strict

type Fields = {[unknown]: unknown}
-- A pair of tables under comparison: the array part up to `size` first, then the other keys that differ.
type Pair = {
    left: Fields,
    right: Fields,
    size: number,
    index: number,
    keys: {unknown}?,
    position: number,
    key: unknown,
}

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

local function step(key: unknown): string
    if type(key) == "string" and #key <= LIMIT and string.find(key, "^[%a_][%w_]*$") then
        return "." .. key
    end
    return `[{display(key, 1)}]`
end

-- The end of the path to the current pair, enough to fill a message.
local function path_of(stack: {Pair}): string
    local path = ""
    for depth = #stack, 1, -1 do
        path = step(stack[depth].key) .. path
        if #path > LIMIT then
            return "..." .. string.sub(path, -LIMIT)
        end
    end
    return path
end

local function mismatch(path: string, actual: unknown, expected: unknown): string
    local from = 1
    local note = ""
    if type(actual) == "string" and type(expected) == "string" and math.max(#actual, #expected) > LIMIT then
        from = first_difference(actual, expected)
        note = `, first difference at byte {from}`
    end
    return ("%sexpected %s (%s), got %s (%s)%s"):format(
        if path == "" then "" else path .. ": ",
        display(expected, from), kind(expected), display(actual, from), kind(actual), note
    )
end

local function rank(key: unknown): number
    return if type(key) == "number" then 1 elseif type(key) == "string" then 2 else 3
end

-- Numbers, then strings, then the rest. Keys of the other types have no order among themselves.
local function before(left: unknown, right: unknown): boolean
    if type(left) == "number" and type(right) == "number" then
        return left < right
    elseif type(left) == "string" and type(right) == "string" then
        return left < right
    end
    return rank(left) < rank(right)
end

local function is_plain_table(value: unknown): boolean
    return type(value) == "table" and not has_metatable(value)
end

-- Compares everything but the contents of two plain tables.
local function same(actual: unknown, expected: unknown): boolean
    if type(actual) == "buffer" and type(expected) == "buffer" then
        return buffer.tostring(actual) == buffer.tostring(expected)
    end
    return actual == expected
end

local function describe(path: string, actual: unknown, expected: unknown): string
    local message = mismatch(path, actual, expected)
    if type(actual) ~= "buffer" or type(expected) ~= "buffer" then
        return message
    end
    local at = first_difference(buffer.tostring(actual), buffer.tostring(expected)) - 1
    local function byte(bytes: buffer): string
        return if at < buffer.len(bytes) then tostring(buffer.readu8(bytes, at)) else "the end"
    end
    return `{message}, first difference at offset {at}: expected {byte(expected)}, got {byte(actual)}`
end

local function remaining_keys(pair: Pair): {unknown}
    local left, right, size = pair.left, pair.right, pair.size
    local keys: {unknown} = {}
    local function in_array(key: unknown): boolean
        return type(key) == "number" and key >= 1 and key <= size and key % 1 == 0
    end
    for key, value in left do
        if value ~= right[key] and not in_array(key) then
            table.insert(keys, key)
        end
    end
    for key in right do
        if left[key] == nil and not in_array(key) then
            table.insert(keys, key)
        end
    end
    table.sort(keys, before)
    return keys
end

-- Moves to the next key whose values are not the same value. Returns false at the end.
local function advance(pair: Pair): boolean
    local left, right = pair.left, pair.right
    for index = pair.index + 1, pair.size do
        if left[index] ~= right[index] then
            pair.index = index
            pair.key = index
            return true
        end
    end
    pair.index = pair.size
    local keys = pair.keys or remaining_keys(pair)
    pair.keys = keys
    pair.position += 1
    pair.key = keys[pair.position]
    return pair.key ~= nil
end

-- Returns a message for the first difference, or nil when the values are equal.
-- The stack keeps deep and cyclic values off the call stack.
local function difference(actual: unknown, expected: unknown): string?
    local stack: {Pair} = {}
    -- A pair in progress (a cycle) or already found equal needs no second visit.
    local seen: {[Fields]: {[Fields]: boolean}} = {}

    -- Returns false when the values differ. Two plain tables go on the stack.
    local function visit(left: unknown, right: unknown): boolean
        if left == right or not (is_plain_table(left) and is_plain_table(right)) then
            return same(left, right)
        end
        local a, b = left :: Fields, right :: Fields
        local compared = seen[a]
        if compared == nil then
            compared = {}
            seen[a] = compared
        end
        if not compared[b] then
            compared[b] = true
            table.insert(stack, {
                left = a, right = b, size = math.max(#a, #b), index = 0, keys = nil, position = 0, key = nil,
            })
        end
        return true
    end

    if not visit(actual, expected) then
        return describe("", actual, expected)
    end
    while #stack > 0 do
        local pair = stack[#stack]
        if not advance(pair) then
            table.remove(stack)
        else
            local left, right = pair.left[pair.key], pair.right[pair.key]
            if not visit(left, right) then
                return describe(path_of(stack), left, right)
            end
        end
    end
    return nil
end

local function equal(actual: unknown, expected: unknown)
    local found = difference(actual, expected)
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
