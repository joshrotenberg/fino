--!strict
-- fino: script
-- Search the files below a directory for a text, and print path, line number and line.
-- TEXT is plain text, not a pattern. Binary files, `.git` and `node_modules` are skipped.
-- Usage: fino search-files.luau TEXT [DIRECTORY]
-- Replaces: `grep -rnIF --exclude-dir=.git --exclude-dir=node_modules TEXT .` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local text = argv[1]
if text == nil or text == "" or #argv > 2 then
    error("usage: search-files.luau TEXT [DIRECTORY]", 0)
end

local function searchFile(file: string)
    local contents = fs.read(ctx, file)
    -- A zero byte is how grep recognises a binary file too.
    if string.find(contents, "\0", 1, true) or not string.find(contents, text, 1, true) then
        return
    end
    for number, line in string.split(contents, "\n") do
        if string.find(line, text, 1, true) then
            io.write_line(ctx, `{file}:{number}:{string.gsub(line, "\r$", "")}`)
        end
    end
end

-- fs.walk cannot leave out a directory, so this goes down with fs.list.
local function searchDirectory(directory: string)
    for _, entry in fs.list(ctx, directory) do
        local child = path.join(ctx, directory, entry.name)
        if entry.kind == "file" then
            searchFile(child)
        elseif entry.kind == "directory" and entry.name ~= ".git" and entry.name ~= "node_modules" then
            searchDirectory(child)
        end
    end
end

searchDirectory(argv[2] or ".")
