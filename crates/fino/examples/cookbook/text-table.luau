--!strict
-- fino: script
-- Turn a CSV file with a header into a Markdown table with even columns.
-- Usage: fino text-table.luau FILE
-- Replaces: `sed 's/,/ | /g; s/^/| /; s/$/ |/' prices.csv` and a separator row by hand (shell)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local file = argv[1] or process.exit(ctx, 2, "usage: text-table.luau FILE")
local rows = csv.decode(fs.read(ctx, file))
local header = rows[1] or error(`{file} has no header row`)

local widths: {number} = {}
for index, row in rows do
    if #row > #header then
        error(`{file}: row {index} has {#row} fields, the header has {#header}`)
    end
    for column in header do
        -- A bar would start a new cell and a line break would end the table.
        local cell = string.gsub(row[column] or "", "|", "\\|")
        cell = string.gsub(string.gsub(cell, "\r\n", "\n"), "[\r\n]", "<br>")
        row[column] = cell
        -- Three dashes are the shortest separator that every Markdown reader accepts.
        widths[column] = math.max(widths[column] or 3, utf8.len(cell) or #cell)
    end
end

local separator: {string} = {}
for column, width in widths do
    separator[column] = string.rep("-", width)
end
table.insert(rows, 2, separator)

for _, row in rows do
    local cells: {string} = {}
    for column, cell in row do
        cells[column] = cell .. string.rep(" ", widths[column] - (utf8.len(cell) or #cell))
    end
    io.write_line(ctx, `| {table.concat(cells, " | ")} |`)
end
