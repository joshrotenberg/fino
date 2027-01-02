--!strict
-- fino: script
-- Count the lines of code below a directory by file extension, without blank lines.
-- Comments count as lines. Binary files, hidden directories and `node_modules`, `target` and `dist`
-- are skipped. What cannot be read is named on stderr.
-- Exits with 1 when something could not be read, and 2 for wrong usage.
-- Usage: fino count-lines.luau [DIRECTORY]
-- Replaces: `git ls-files '*.rs' | xargs cat | grep -c '[^[:space:]]'` for each extension (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv > 1 then process.exit(ctx, 2, "usage: count-lines.luau [DIRECTORY]") end
type Count = {extension: string, files: number, lines: number}

local skipped = {node_modules = true, target = true, dist = true}
local counts: {[string]: Count} = {}
local total: Count = {extension = "total", files = 0, lines = 0}
local unreadable = 0
-- Calls fs.read or fs.list, and gives a warning and nil when that fails.
local function try<T>(read: (any, string) -> T, place: string): T?
    local ok, result = pcall(read, ctx, place)
    if not ok then
        unreadable += 1
        io.write_error_line(ctx, string.match(tostring(result), "[^\n]+") or place)
    end
    return if ok then result else nil
end
-- fs.walk cannot leave out a directory, so this goes down with fs.list.
local function countDirectory(directory: string)
    for _, entry in try(fs.list, directory) or {} do
        local child = path.join(ctx, directory, entry.name)
        local text = if entry.kind == "file" then try(fs.read, child) else nil
        if entry.kind == "directory" and string.sub(entry.name, 1, 1) ~= "." and not skipped[entry.name] then
            countDirectory(child)
        elseif text ~= nil and string.find(text, "\0", 1, true) == nil then
            -- Each match is the rest of a line from its first visible character.
            local _, lines = string.gsub(text, "%S[^\n]*", "")
            local extension = string.match(entry.name, "(%.[^.]+)$") or "(none)"
            counts[extension] = counts[extension] or {extension = extension, files = 0, lines = 0}
            for _, row in {counts[extension], total} do
                row.files += 1
                row.lines += lines
            end
        end
    end
end
local root = argv[1] or "."
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
countDirectory(root)

local rows: {Count} = {}
for _, count in counts do table.insert(rows, count) end
table.sort(rows, function(a: Count, b: Count): boolean
    return if a.lines ~= b.lines then a.lines > b.lines else a.extension < b.extension
end)
for _, row in table.move({total}, 1, 1, #rows + 1, rows) do
    io.write_line(ctx, string.format("%-10s %5d files %8d lines", row.extension, row.files, row.lines))
end
if unreadable > 0 then process.exit(ctx, 1, `{unreadable} files or directories could not be read`) end
