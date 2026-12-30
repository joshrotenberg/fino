--!strict
-- fino: script
-- Trim the cells of a CSV file and drop blank and repeated rows.
-- The first copy of a repeated row stays. The clean file goes to stdout and the counts to stderr.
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

-- Reads the rows, and fails when a quoted field is never closed and swallows the rest of the file.
local function read_rows(file: string): {{string}}
    local rows = csv.decode(fs.read(ctx, file) .. "\nEND\n")
    if table.concat(table.remove(rows) or {}) ~= "END" then
        error(`{file}: a quote opened in row {#rows + 1} is never closed`, 0)
    end
    return rows
end

local function trim(cell: string): string
    return string.match(cell, "^%s*(.-)%s*$") or cell
end

local kept: {{string}} = {}
local seen: {[string]: boolean} = {}
local blank, repeated = 0, 0
for index, cells in read_rows(file) do
    local row = array.map(trim, cells)
    -- Encoded text tells {"a,b"} from {"a", "b"}, which a plain join does not.
    local identity = csv.encode({row})
    if table.concat(row) == "" then
        blank += 1
    elseif seen[identity] then
        repeated += 1
    elseif #kept > 0 and #row ~= #kept[1] then
        error(`{file}: row {index} has {#row} fields, the first row has {#kept[1]}`, 0)
    else
        seen[identity] = true
        table.insert(kept, row)
    end
end
io.write(ctx, csv.encode(kept))
io.write_error_line(ctx, `kept {#kept} rows, dropped {blank} blank and {repeated} repeated`)
