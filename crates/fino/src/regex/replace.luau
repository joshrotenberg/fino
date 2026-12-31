--!strict
-- `regex.replace_all`. The native part handles a template. A function is called
-- from here, so that it can wait and an error it raises reaches the caller as it is.
type Match = {read start: number, read finish: number, read text: string}
type Replace = (match: Match) -> string

local expand: (pattern: string, text: string, template: unknown) -> string,
    matches: (pattern: string, text: string) -> {Match},
    max_bytes: number = ...

return function(pattern: string, text: string, replacement: string | Replace): string
    if type(replacement) ~= "function" then
        return expand(pattern, text, replacement)
    end
    local parts: {string} = {}
    local size, position = 0, 1
    local function add(part: string)
        size += #part
        if size > max_bytes then
            error(`regex.replace_all: result exceeds {max_bytes // 2 ^ 20} MiB`, 0)
        end
        table.insert(parts, part)
    end
    for _, match in matches(pattern, text) do
        local new: unknown = replacement(match)
        if type(new) ~= "string" then
            error(`regex.replace_all: the function returned {type(new)} for the match at byte {match.start}, expected a string`, 0)
        end
        add(string.sub(text, position, match.start - 1))
        add(new)
        position = match.finish + 1
    end
    add(string.sub(text, position))
    return table.concat(parts)
end
