--!strict
-- Two application-owned grammars for the comparison. Accept an explicit string list.
export type FileArgs = {kind: "file", directory: string, recursive: boolean, format: "text" | "csv"}
export type ReplayArgs = {kind: "replay", database: string, limit: number}
type Message = {kind: "help", text: string} | {kind: "error", text: string}
export type Result = FileArgs | ReplayArgs | Message

local fileHelp = "Usage: file-summary DIRECTORY [-r|--recursive] [--format text|csv]"
local journalHelp = "Usage: journal replay DATABASE [--limit N]"

local function parse(argv: {string}): Result
    local file = argv[1] == "file-summary"
    local usage = if file then fileHelp else journalHelp
    if not file and argv[1] ~= "journal" then
        return {kind = "error", text = "expected file-summary or journal"}
    end
    if not file and (argv[2] == "-h" or argv[2] == "--help") then
        return {kind = "help", text = usage}
    end
    if not file and argv[2] ~= "replay" then
        return {kind = "error", text = "expected journal replay"}
    end
    local index = if file then 2 else 3
    local path: string? = nil
    local options = true
    local recursive = false
    local format: "text" | "csv" = "text"
    local limit = 10
    while index <= #argv do
        local token = argv[index]
        if options and token == "--" then
            options = false
        elseif options and (token == "--help" or token == "-h") then
            return {kind = "help", text = usage}
        elseif options and file and (token == "--recursive" or token == "-r") then
            recursive = true
        elseif options and file and token == "--format" then
            index += 1
            local value = argv[index]
            if value ~= "text" and value ~= "csv" then
                return {kind = "error", text = "--format expects text or csv"}
            end
            format = if value == "csv" then "csv" else "text"
        elseif options and not file and token == "--limit" then
            index += 1
            local tokenValue = argv[index]
            local value = if tokenValue and tokenValue:match("^%d+$") then tonumber(tokenValue) else nil
            if not value or value < 1 or value > 2^53 - 1 then
                return {kind = "error", text = "--limit expects a positive integer up to 9007199254740991"}
            end
            limit = value
        elseif options and token:sub(1, 1) == "-" then
            return {kind = "error", text = "unknown option " .. token}
        elseif path then
            return {kind = "error", text = "unexpected operand " .. token}
        else
            path = token
        end
        index += 1
    end
    if not path then
        return {kind = "error", text = usage}
    end
    if file then
        return {kind = "file", directory = path, recursive = recursive, format = format}
    end
    return {kind = "replay", database = path, limit = limit}
end

return {parse = parse}
