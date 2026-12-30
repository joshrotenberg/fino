--!strict
-- Reads program status (OSC 7501) from raw terminal output.
-- https://www.superlogical.com/rex/docs/build/program-status
local base64 = require("@fino/base64")

export type State = "idle" | "working" | "done" | "blocked" | "error" | "clear"
export type Report = {
    read type: "report",
    read state: State,
    -- "" is the program itself. Subtasks have a path such as "build/linux".
    read id: string,
    read kind: string?,
    read progress: number?,
    read app: string?,
    read title: string?,
    read msg: string?,
}
-- A program asks whether the terminal reads status, then for its device attributes.
export type Event = Report | {read type: "status_query"} | {read type: "attributes_query"}

local INTRO = "\27]7501;"
-- The longest sequence that the protocol allows, with its introducer and terminator.
local MAX_SEQUENCE = 4096
local MAX_BODY = MAX_SEQUENCE - #INTRO - 1

local STATES: {[string]: State} = {
    idle = "idle", working = "working", done = "done", blocked = "blocked", error = "error", clear = "clear",
}
local KINDS = {permission = true, question = true, auth = true}

local function trim(text: string): string
    return (text:gsub("^%s+", ""):gsub("%s+$", ""))
end

local function validId(id: string): boolean
    if #id > 128 then
        return false
    end
    local segments = id:split("/")
    for _, segment in segments do
        if #segment > 32 or not segment:find("^[%w_.+-]+$") then
            return false
        end
    end
    return #segments <= 8
end

-- Returns nil for text that a terminal has to refuse.
local function decodeText(encoded: string, limit: number): string?
    local bare = encoded:gsub("=+$", "")
    if #encoded > limit then
        return nil
    end
    local ok, text = pcall(base64.decode, bare .. string.rep("=", -#bare % 4))
    if not ok or not utf8.len(text) or text:find("%c") or text:find("\194[\128-\159]") then
        return nil
    end
    return text
end

local function parse(body: string): Event?
    if trim(body) == "?" then
        return {type = "status_query"}
    end
    local fields: {[string]: string} = {}
    for _, pair in body:split(":") do
        local key, value = pair:match("^%s*(%l+)%s*=%s*([%w_.,+/=-]*)%s*$")
        if key and value then
            fields[key] = value
        end
    end
    local state = STATES[fields.state or ""]
    if not state or (fields.id and not validId(fields.id)) then
        return nil
    end
    local title, msg = fields.title, fields.msg
    if title then
        title = decodeText(title, 256)
        if not title then
            return nil
        end
    end
    if msg then
        msg = decodeText(msg, 2732)
        if not msg then
            return nil
        end
    end
    local app = fields.app
    local progress = if state == "working" or state == "blocked" then tonumber((fields.progress or ""):match("^%d+$")) else nil
    return {
        type = "report",
        state = state,
        id = fields.id or "",
        kind = if state == "blocked" and KINDS[fields.kind or ""] then fields.kind else nil,
        progress = if progress and progress <= 100 then progress else nil,
        app = if app and #app <= 32 and app:find("^[%w_.+-]+$") then app else nil,
        title = title,
        msg = msg,
    }
end

-- Returns a function that takes the next chunk of output and returns the events that it completes.
-- A sequence can be split anywhere between chunks. At most one sequence is kept in memory.
local function decoder(): (chunk: string) -> {Event}
    local pending = ""
    local oversized = false

    return function(chunk: string): {Event}
        local events: {Event} = {}
        local data = pending .. chunk
        local at = 1
        pending = ""
        while true do
            local start = data:find("\27", at, true)
            if not start then
                break
            end
            local rest = data:sub(start, start + #INTRO - 1)
            if rest == INTRO then
                local first = start + #INTRO
                -- BEL or ESC \ ends the sequence. CAN, SUB or any other escape aborts it.
                local stop = data:find("[\7\24\26\27]", first)
                local byte = if stop then data:byte(stop) else nil
                if not stop or (byte == 27 and stop == #data) then
                    local length = (stop or #data + 1) - first
                    oversized = oversized or length > MAX_BODY
                    pending = if oversized then INTRO .. data:sub(stop or #data + 1) else data:sub(start)
                    break
                end
                local terminated = byte == 7 or data:sub(stop, stop + 1) == "\27\\"
                if terminated and not oversized and stop - first <= MAX_BODY then
                    local event = parse(data:sub(first, stop - 1))
                    if event then
                        table.insert(events, event)
                    end
                end
                oversized = false
                at = if byte == 27 and not terminated then stop else stop + 1
            elseif rest:find("^\27%[0?c") then
                table.insert(events, {type = "attributes_query"} :: Event)
                at = start + 2
            elseif #rest < #INTRO and (INTRO:sub(1, #rest) == rest or rest == "\27[" or rest == "\27[0") then
                pending = rest
                break
            else
                at = start + 1
            end
        end
        return events
    end
end

return table.freeze({
    decoder = decoder,
    -- Send these in the order in which the questions arrive. A program that gets its device
    -- attributes first takes that as "this terminal does not read status".
    STATUS_REPLY = "\27]7501;?\27\\",
    ATTRIBUTES_REPLY = "\27[?62c",
})
