--!strict
-- JSON for the tool's own files. `@fino/json` does not keep the order of an
-- object's keys, and here the order carries meaning: manifest.json lists the
-- columns in it, and yields.json lists the preferred yield first. `decode`
-- remembers it, `keys` returns it, and `encode` writes it back. A member that
-- is null reads as absent, and is null again when written. The documents the
-- benchmarks measure go through `@fino/json`.
local json = require("@fino/json")

-- The key order of objects, the members written as null while they are absent,
-- and which tables are arrays.
local orders: {[any]: {string}} = setmetatable({}, {__mode = "k"}) :: any
local nulls: {[any]: {[string]: boolean}} = setmetatable({}, {__mode = "k"}) :: any
local arrays: {[any]: boolean} = setmetatable({}, {__mode = "k"}) :: any

-- The members of an object: as the file had them, new ones after those by name.
local function keys(object: {[string]: any}, with_nulls: boolean?): {string}
    local result: {string} = {}
    local seen: {[string]: boolean} = {}
    local null = nulls[object] or {}
    for _, key in orders[object] or {} do
        if not seen[key] and (object[key] ~= nil or (with_nulls and null[key])) then
            seen[key] = true
            table.insert(result, key)
        end
    end
    local added: {string} = {}
    for key in object do
        if not seen[key] then
            table.insert(added, key)
        end
    end
    table.sort(added)
    table.move(added, 1, #added, #result + 1, result)
    return result
end

-- Mark a table as an array, for when it is empty.
local function array<T>(values: {T}): {T}
    arrays[values] = true
    return values
end

local function is_array(value: any): boolean
    return arrays[value] == true
end

-- Give an object the order its members are written in. A name that ends in
-- `?` is written as null when the object has no such member.
local function ordered<T>(object: T, names: {string}): T
    local order: {string} = {}
    local null: {[string]: boolean} = {}
    for _, name in names do
        local key = name:gsub("%?$", "")
        null[key] = key ~= name
        table.insert(order, key)
    end
    orders[object] = order
    nulls[object] = null
    return object
end

local ESCAPES: {[string]: string} = {b = "\b", f = "\f", n = "\n", r = "\r", t = "\t", ['"'] = '"', ["\\"] = "\\", ["/"] = "/"}

type Cursor = {text: string, at: number}

local function located(cursor: Cursor, message: string): string
    return `{message} at byte {cursor.at}`
end

local function skip_space(cursor: Cursor)
    cursor.at = (cursor.text:find("[^ \t\r\n]", cursor.at)) or #cursor.text + 1
end

local function hex(cursor: Cursor, at: number): number
    local digits = cursor.text:match("^%x%x%x%x", at)
    if digits == nil then
        error(located(cursor, "invalid \\u escape"), 0)
    end
    return tonumber(digits, 16) :: number
end

local function read_string(cursor: Cursor): string
    local text = cursor.text
    local at = cursor.at + 1
    local parts: {string} = {}
    while true do
        local stop = text:find('[%c"\\]', at)
        if stop == nil then
            error(located(cursor, "unterminated string"), 0)
        end
        table.insert(parts, text:sub(at, stop - 1))
        local found = text:sub(stop, stop)
        if found == '"' then
            cursor.at = stop + 1
            return table.concat(parts)
        elseif found ~= "\\" then
            if found ~= "\127" then
                error(located(cursor, "control character in a string"), 0)
            end
            table.insert(parts, found)
            at = stop + 1
        else
            local kind = text:sub(stop + 1, stop + 1)
            if kind == "u" then
                local code = hex(cursor, stop + 2)
                at = stop + 6
                if code >= 0xD800 and code < 0xDC00 and text:sub(at, at + 1) == "\\u" then
                    local low = hex(cursor, at + 2)
                    if low >= 0xDC00 and low < 0xE000 then
                        code = 0x10000 + (code - 0xD800) * 0x400 + (low - 0xDC00)
                        at += 6
                    end
                end
                table.insert(parts, utf8.char(if code >= 0xD800 and code < 0xE000 then 0xFFFD else code))
            else
                local plain = ESCAPES[kind]
                if plain == nil then
                    error(located(cursor, "invalid escape"), 0)
                end
                table.insert(parts, plain)
                at = stop + 2
            end
        end
    end
end

local function read_number(cursor: Cursor): number
    local stop = cursor.at
    local matched = cursor.text:match("^-?%d+%.?%d*[eE]?[-+]?%d*", stop)
    local value = if matched then tonumber(matched) else nil
    if matched == nil or value == nil or matched:find("^-?0%d") then
        error(located(cursor, "unexpected character"), 0)
    end
    cursor.at = stop + #matched
    return value
end

local read_value: (Cursor) -> any

-- Step over `,` or the closing bracket; true when the container goes on.
local function continues(cursor: Cursor, closing: string): boolean
    skip_space(cursor)
    local found = cursor.text:sub(cursor.at, cursor.at)
    cursor.at += 1
    if found ~= "," and found ~= closing then
        cursor.at -= 1
        error(located(cursor, `expected "," or "{closing}"`), 0)
    end
    return found == ","
end

local function empty_container(cursor: Cursor, closing: string): boolean
    cursor.at += 1
    skip_space(cursor)
    if cursor.text:sub(cursor.at, cursor.at) ~= closing then
        return false
    end
    cursor.at += 1
    return true
end

local function read_array(cursor: Cursor): {any}
    local values: {any} = array({})
    if empty_container(cursor, "]") then
        return values
    end
    repeat
        local value = read_value(cursor)
        table.insert(values, if value == nil then json.null else value)
    until not continues(cursor, "]")
    return values
end

local function read_object(cursor: Cursor): {[string]: any}
    local object: {[string]: any} = {}
    local order: {string} = {}
    local null: {[string]: boolean} = {}
    orders[object] = order
    nulls[object] = null
    if empty_container(cursor, "}") then
        return object
    end
    repeat
        skip_space(cursor)
        if cursor.text:sub(cursor.at, cursor.at) ~= '"' then
            error(located(cursor, "expected a key"), 0)
        end
        local key = read_string(cursor)
        skip_space(cursor)
        if cursor.text:sub(cursor.at, cursor.at) ~= ":" then
            error(located(cursor, 'expected ":"'), 0)
        end
        cursor.at += 1
        object[key] = read_value(cursor)
        null[key] = object[key] == nil
        table.insert(order, key)
    until not continues(cursor, "}")
    return object
end

local LITERALS: {{word: string, value: any}} = {
    {word = "true", value = true}, {word = "false", value = false}, {word = "null", value = nil},
}

function read_value(cursor: Cursor): any
    skip_space(cursor)
    local first = cursor.text:sub(cursor.at, cursor.at)
    if first == "{" then
        return read_object(cursor)
    elseif first == "[" then
        return read_array(cursor)
    elseif first == '"' then
        return read_string(cursor)
    end
    for _, literal in LITERALS do
        if cursor.text:sub(cursor.at, cursor.at + #literal.word - 1) == literal.word then
            cursor.at += #literal.word
            return literal.value
        end
    end
    return read_number(cursor)
end

-- Decode a document. An object member that is null reads as absent.
local function decode(text: string): any
    local cursor = {text = text, at = 1}
    local value = read_value(cursor)
    skip_space(cursor)
    if cursor.at <= #text then
        error(located(cursor, "unexpected text after the document"), 0)
    end
    return value
end

local function escape_character(character: string): string
    local code = utf8.codepoint(character)
    if code < 0x10000 then
        return string.format("\\u%04x", code)
    end
    code -= 0x10000
    return string.format("\\u%04x\\u%04x", 0xD800 + code // 0x400, 0xDC00 + code % 0x400)
end

local SHORT = {['"'] = '\\"', ["\\"] = "\\\\", ["\n"] = "\\n", ["\r"] = "\\r", ["\t"] = "\\t", ["\b"] = "\\b", ["\f"] = "\\f"}

local function write_string(value: string): string
    local escaped = value:gsub('["\\\n\r\t\b\f]', SHORT):gsub("[%z\1-\31]", escape_character)
    return `"{escaped:gsub(utf8.charpattern, function(character)
        return if #character > 1 then escape_character(character) else character
    end)}"`
end

-- Encode with one member or element a line, `indent` spaces a level. An empty
-- table is an object unless `array` or `decode` made it.
local function encode(value: any, indent: number): string
    local parts: {string} = {}
    local function write(item: any, depth: number)
        if item == nil or item == json.null then
            table.insert(parts, "null")
        elseif type(item) == "string" then
            table.insert(parts, write_string(item))
        elseif type(item) == "number" then
            assert(item == item and math.abs(item) < math.huge, "JSON numbers must be finite")
            table.insert(parts, tostring(item))
        elseif type(item) == "boolean" then
            table.insert(parts, tostring(item))
        elseif type(item) == "table" then
            local is_array = arrays[item] or #item > 0
            local names = if is_array then {} else keys(item, true)
            local count = if is_array then #item else #names
            if count == 0 then
                table.insert(parts, if is_array then "[]" else "{}")
                return
            end
            local margin = "\n" .. (" "):rep(indent * (depth + 1))
            table.insert(parts, if is_array then "[" else "{")
            for index = 1, count do
                table.insert(parts, if index > 1 then "," .. margin else margin)
                if is_array then
                    write(item[index], depth + 1)
                else
                    table.insert(parts, write_string(names[index]) .. ": ")
                    write(item[names[index]], depth + 1)
                end
            end
            table.insert(parts, "\n" .. (" "):rep(indent * depth) .. if is_array then "]" else "}")
        else
            error(`cannot encode {type(item)} as JSON`)
        end
    end
    write(value, 0)
    return table.concat(parts)
end

return {decode = decode, encode = encode, keys = keys, array = array, is_array = is_array, ordered = ordered, null = json.null}
