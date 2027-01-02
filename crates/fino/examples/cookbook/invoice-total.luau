--!strict
-- fino: script
-- Total an item,quantity,price CSV file and add tax, in whole cents.
-- Each line and the tax are rounded to the nearest cent, with halves up.
-- Exits with 1 when FILE cannot be read or added up, and 2 for wrong usage.
-- Usage: fino invoice-total.luau FILE TAX_PERCENT
-- Replaces: `awk -F, '{s += $2 * $3} END {printf "%.2f\n", s * 1.19}' invoice.csv` (shell)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: invoice-total.luau FILE TAX_PERCENT"
if #argv < 2 then process.exit(ctx, 2, usage) end
local file, percent = argv[1], argv[2]

-- Read a decimal as a whole number of its smallest unit: "2.5" with 2 places is 250.
-- Going through 2.5 * 100 can lose a cent, because most decimals have no exact number.
local function units(text: string, places: number, what: string): number
    local whole, fraction = string.match(text, "^(%d+)%.?(%d*)$")
    if whole == nil or fraction == nil or #fraction > places then
        return process.exit(ctx, 1, `{what} must be a number with at most {places} decimals, got "{text}"`)
    end
    return tonumber(whole .. fraction .. string.rep("0", places - #fraction)) :: number
end

-- Divide and round halves up, and refuse a value that a number cannot hold exactly.
local function divide(value: number, by: number): number
    if not (value < 2 ^ 52) then process.exit(ctx, 1, "the amounts are too large to add exactly") end
    return (value + by // 2) // by
end

local function money(cents: number): string
    return string.format("%10d.%02d", cents // 100, cents % 100)
end

if string.find(percent, "^%d+%.?%d?%d?%d?$") == nil then
    process.exit(ctx, 2, `TAX_PERCENT must be a number with at most 3 decimals, got "{percent}"`)
end
local rate = units(percent, 3, "TAX_PERCENT")
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, rows = pcall(csv.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(rows), "[^\n]+")}`) end
if table.concat(table.remove(rows, 1) or {}, ",") ~= "item,quantity,price" then
    process.exit(ctx, 1, `{file}: the first row must be item,quantity,price`)
end

local subtotal = 0
local lines: {string} = {}
for index, row in rows do
    local where = `{file}: row {index + 1}`
    if #row ~= 3 then
        process.exit(ctx, 1, `{where} has {#row} fields, not 3`)
    end
    local cents = divide(units(row[2], 2, `{where}: quantity`) * units(row[3], 2, `{where}: price`), 100)
    subtotal += cents
    table.insert(lines, `{money(cents)}  {row[1]}`)
end

local tax = divide(subtotal * rate, 100000)
table.insert(lines, `{money(subtotal)}  subtotal`)
table.insert(lines, `{money(tax)}  tax {percent}%`)
table.insert(lines, `{money(subtotal + tax)}  total`)
io.write_line(ctx, table.concat(lines, "\n"))
