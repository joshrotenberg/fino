--!strict
local fs = require("@fino/fs-types")

export type Args = { file: string }
export type Row = { file: string, bytes: number, lines: number, words: number }
export type Context = fs.Context

local function count(text: string, filename: string): Row
    local lines, words = 0, 0
    local in_word = false
    for i = 1, #text do
        local byte = string.byte(text, i)
        local space = byte == 32 or (byte >= 9 and byte <= 13)
        if byte == 10 then
            lines += 1
        end
        if not space and not in_word then
            words += 1
        end
        in_word = not space
    end
    if #text > 0 and string.sub(text, -1) ~= "\n" then
        lines += 1
    end
    return { file = filename, bytes = #text, lines = lines, words = words }
end

local input = {
    type = "object",
    properties = { file = { type = "string", minLength = 1 } },
    required = { "file" },
    additionalProperties = false,
}

local output = {
    type = "object",
    properties = {
        file = { type = "string" },
        bytes = { type = "integer", minimum = 0 },
        lines = { type = "integer", minimum = 0 },
        words = { type = "integer", minimum = 0 },
    },
    required = { "file", "bytes", "lines", "words" },
    additionalProperties = false,
}

return {
    description = "Count bytes, lines, and words in one file in the configured directory.",
    input = input,
    output = output,
    count = count,
}
