--!strict
-- fino: script
-- Draw a text bar chart from name,value lines on standard input.
-- Exits with 1 for a line that cannot be drawn, and 2 for wrong usage.
-- Usage: du -sk * | awk '{print $2 "," $1}' | fino bar-chart.luau [WIDTH]
-- Replaces: `awk -F, '{printf "%-12s ", $1; for (i = 0; i < $2; i++) printf "#"; print ""}'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local width = tonumber(argv[1] or "40") or 0
if width < 1 or width % 1 ~= 0 or width > 1000 then
    process.exit(ctx, 2, "WIDTH must be a whole number from 1 to 1000")
end

type Bar = {name: string, value: number, text: string}
local bars: {Bar} = {}
local largest, nameWidth, textWidth = 0, 0, 0
local number = 0
for line in function() return io.read_line(ctx) end do
    number += 1
    if string.find(line, "%S") == nil then
        continue
    end
    -- The last comma separates, so a name can have commas.
    local name, text = string.match(line, "^%s*(.-)%s*,%s*([^,%s]+)%s*$")
    local value = tonumber(text or "")
    if name == nil or text == nil or value == nil then
        process.exit(ctx, 1, `line {number}: expected name,value and got "{line}"`)
        return -- so that the checker knows that the values below are not nil
    elseif not (value >= 0 and value < math.huge) then
        process.exit(ctx, 1, `line {number}: a bar cannot show {text}`)
    end
    table.insert(bars, {name = name, value = value, text = text})
    largest = math.max(largest, value)
    nameWidth = math.max(nameWidth, utf8.len(name) or #name)
    textWidth = math.max(textWidth, #text)
end

for _, bar in bars do
    local name = bar.name .. string.rep(" ", nameWidth - (utf8.len(bar.name) or #bar.name))
    local value = string.rep(" ", textWidth - #bar.text) .. bar.text
    -- When every value is 0 there is no largest bar to compare with.
    local length = if largest > 0 then math.round(bar.value / largest * width) else 0
    io.write_line(ctx, `{name}  {value}{if length > 0 then "  " else ""}{string.rep("#", length)}`)
end
