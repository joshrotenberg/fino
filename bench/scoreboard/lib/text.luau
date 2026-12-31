--!strict
-- Words, numbers and escapes shared by the harness, the page and the table.

local ELLIPSIS = "…"

-- Lengths and cuts count characters, not bytes, so a cut never splits one.
local function length(value: string): number
    return utf8.len(value) or #value
end

local function first_characters(value: string, count: number): string
    local past = utf8.offset(value, count + 1)
    return if past == nil then value else value:sub(1, past - 1)
end

local function last_characters(value: string, count: number): string
    local start = utf8.offset(value, -count)
    return if start == nil then value else value:sub(start)
end

-- Replace every byte that is not valid UTF-8, so that the output of any
-- program can go into JSON, a pattern search and the page.
local function valid_utf8(value: string): string
    local parts: {string} = {}
    local start = 1
    while true do
        local count, bad = utf8.len(value, start)
        if count ~= nil or bad == nil then
            table.insert(parts, value:sub(start))
            return table.concat(parts)
        end
        table.insert(parts, value:sub(start, bad - 1))
        table.insert(parts, "\u{FFFD}")
        start = bad + 1
        if start > #value then
            return table.concat(parts)
        end
    end
end

local function strip_ansi(value: string): string
    return (value:gsub("\27%[[%d;]*%a", ""))
end

-- One line: every run of whitespace becomes one space.
local function one_line(value: string): string
    local words: {string} = {}
    for word in value:gmatch("%S+") do
        table.insert(words, word)
    end
    return table.concat(words, " ")
end

local function trim(value: string): string
    return value:match("^%s*(.-)%s*$") or ""
end

local function first_line(value: string): string
    for line in strip_ansi(value):gmatch("[^\r\n]+") do
        if line:find("%S") then
            return trim(line)
        end
    end
    return ""
end

-- One line of a program's output for a failure message: the start, where the
-- error usually is, and the end.
local function excerpt(value: string, limit: number): string
    local line = one_line(value)
    if length(line) <= limit then
        return line
    end
    return first_characters(line, limit * 2 // 3) .. " " .. ELLIPSIS .. " " .. last_characters(line, math.ceil(limit / 3))
end

-- `value` with `digits` decimals and commas between thousands.
local function grouped(value: number, digits: number?): string
    local plain = string.format(`%.{digits or 0}f`, value)
    local sign, whole, rest = plain:match("^(%-?)(%d+)(.*)$")
    if whole == nil then
        return plain
    end
    local commas = whole:reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "")
    return `{sign}{commas}{rest}`
end

-- `1 run`, `3 runs`, `7 launches`, `5 passes`.
local function plural(count: number, noun: string): string
    if count == 1 then
        return `1 {noun}`
    end
    local sibilant = noun:find("[sxz]$") or noun:find("[cs]h$")
    return `{grouped(count)} {noun}{if sibilant then "es" else "s"}`
end

-- A share such as the socket-error limit as a whole percentage.
local function whole_percent(share: number): string
    return string.format("%.0f%%", share * 100)
end

-- `1.1 ms`, `109 µs`: a duration for a sentence.
local function duration(seconds: number): string
    if seconds >= 1e-3 then
        return string.format("%.1f ms", seconds * 1e3)
    end
    return string.format(if seconds >= 1e-5 then "%.0f µs" else "%.1f µs", seconds * 1e6)
end

local ENTITIES = {["&"] = "&amp;", ["<"] = "&lt;", [">"] = "&gt;", ['"'] = "&quot;", ["'"] = "&#x27;"}

local function escape_html(value: string): string
    return (value:gsub("[&<>\"']", ENTITIES))
end

-- Fill `{name}` placeholders. A name without a value stays as it is written.
local function fill(template: string, values: {[string]: string}): string
    return (template:gsub("{(%w+)}", values))
end

-- Quote a command for a POSIX shell, or for `hyperfine -N`, which splits the same way.
local function shell_join(argv: {string}): string
    local words: {string} = {}
    for _, word in argv do
        if word ~= "" and not word:find("[^%w_@%%+=:,./-]") then
            table.insert(words, word)
        else
            table.insert(words, "'" .. word:gsub("'", `'"'"'`) .. "'")
        end
    end
    return table.concat(words, " ")
end

-- The message of a caught error, without the traceback below it.
local function failure_message(failure: unknown): string
    local first = tostring(failure):match("^[^\r\n]*") or ""
    return (first:gsub("^runtime error: ", ""))
end

local function starts_with(value: string, prefix: string): boolean
    return value:sub(1, #prefix) == prefix
end

return {
    length = length,
    first_characters = first_characters,
    valid_utf8 = valid_utf8,
    strip_ansi = strip_ansi,
    trim = trim,
    first_line = first_line,
    excerpt = excerpt,
    grouped = grouped,
    plural = plural,
    whole_percent = whole_percent,
    duration = duration,
    escape_html = escape_html,
    fill = fill,
    shell_join = shell_join,
    failure_message = failure_message,
    starts_with = starts_with,
}
