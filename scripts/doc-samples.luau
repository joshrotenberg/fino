--!strict
-- The fenced blocks of a documentation page and the comments above them, read
-- the way `crates/fino/tests/docs/markdown.rs` reads them. `playground.luau`
-- runs the blocks and `site.luau` marks the ones that ran.

export type Block = {
    -- The lines of the opening and the closing fence.
    first: number,
    last: number,
    lang: string,
    body: string,
    -- Words of `<!-- sample: ... -->`. A word without a value is "".
    options: {[string]: string},
    -- Text of `<!-- before ... -->`, which runs in front of the block.
    before: string,
    -- The last line of text above the fence.
    lead: string,
}

local HEADER = '--!strict\n--!nolint\n-- fino: script\nlocal ctx = require("@fino/host").arguments(...)\n'

local function options(text: string): {[string]: string}
    local found: {[string]: string} = {}
    -- A quoted value can hold spaces, so take those first.
    for name, value in string.gmatch(text, '([%w_]+)="([^"]*)"') do
        found[name] = value
    end
    local rest = string.gsub(text, '[%w_]+="[^"]*"', "")
    for word in string.gmatch(rest, "%S+") do
        local name, value = string.match(word, "^([^=]+)=?(.*)$")
        found[assert(name)] = value or ""
    end
    return found
end

local function blocks(text: string): {Block}
    local lines = string.split(text, "\n")
    local found: {Block} = {}
    local sample: {[string]: string} = {}
    local before, lead = "", ""
    local index = 1
    while index <= #lines do
        local line = lines[index]
        local indent, ticks, lang = string.match(line, "^(%s*)(```+)%s*(.-)%s*$")
        if indent and ticks and lang then
            local first = index
            local body: {string} = {}
            index += 1
            while index <= #lines do
                local close = string.match(lines[index], "^%s*(`+)%s*$")
                if close and #close >= #ticks then
                    break
                end
                local start = string.match(lines[index], "^%s*") or ""
                table.insert(body, string.sub(lines[index], math.min(#indent, #start) + 1) .. "\n")
                index += 1
            end
            table.insert(found, {
                first = first,
                last = index,
                lang = lang,
                body = table.concat(body),
                options = sample,
                before = before,
                lead = lead,
            })
            sample, before, lead = {}, "", ""
        elseif string.find(line, "^%s*<!%-%-") then
            local comment = {(string.gsub(line, "^%s*<!%-%-", ""))}
            while not string.find(comment[#comment], "-->", 1, true) and index < #lines do
                index += 1
                table.insert(comment, lines[index])
            end
            local inner = string.match(table.concat(comment, "\n"), "^(.-)%-%->") or ""
            local words = string.match(inner, "^%s*sample:(.*)$")
            local code = string.match(inner, "^%s*before\n(.*)$")
            if words then
                sample = options(words)
            elseif code then
                before = string.gsub(code, "%s*$", "") .. "\n"
            end
        elseif string.find(line, "%S") then
            lead = line
        end
        index += 1
    end
    return found
end

--- What a runner puts in front of the block and after it.
local function wrapping(block: Block): (string, string)
    local kind = block.options.wrap
    if kind == nil then
        return block.before, ""
    elseif kind == "ctx" then
        return HEADER .. block.before, ""
    elseif kind == "scope" then
        return HEADER .. 'require("@fino/task").scope(ctx, function(scope)\n' .. block.before, "end)\n"
    end
    error(`unknown wrap={kind}`, 0)
end

return {blocks = blocks, wrapping = wrapping}
