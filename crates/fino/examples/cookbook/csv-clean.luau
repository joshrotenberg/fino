--!strict
-- fino: script
-- Trim the cells of a CSV file and drop blank and repeated rows.
-- The first copy of a repeated row stays. The clean file goes to stdout and the counts to stderr.
-- Exits with 1 when FILE cannot be read or has a bad row, and 2 for wrong usage.
-- Usage: fino csv-clean.luau FILE > clean.csv
-- Replaces: `sed 's/^ *//; s/ *$//; s/ *, */,/g; /^,*$/d' contacts.csv | awk '!seen[$0]++'` for a file without quoted cells (shell)
local array = require("@fino/array")
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: csv-clean.luau FILE") end
local file = argv[1]

local function trim(cell: string): string
    return string.match(cell, "^%s*(.-)%s*$") or cell
end

local kept: {{string}} = {}
local seen: {[string]: boolean} = {}
local blank, repeated = 0, 0
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, records = pcall(csv.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(records), "[^\n]+")}`) end
for index, cells in records do
    local row = array.map(trim, cells)
    -- Encoded text tells {"a,b"} from {"a", "b"}, which a plain join does not.
    local identity = csv.encode({row})
    if table.concat(row) == "" then
        blank += 1
    elseif seen[identity] then
        repeated += 1
    elseif #kept > 0 and #row ~= #kept[1] then
        process.exit(ctx, 1, `{file}: row {index} has {#row} fields, the first row has {#kept[1]}`)
    else
        seen[identity] = true
        table.insert(kept, row)
    end
end
io.write(ctx, csv.encode(kept))
io.write_error_line(ctx, `kept {#kept} rows, dropped {blank} blank and {repeated} repeated`)
