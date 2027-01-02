--!strict
-- Search the Markdown files below a directory for words, and print the best matches first.
-- Every WORD must occur, in any case and form: `run` also finds "running". The line below a file shows where.
-- The index is in memory and is built again for each search.
-- Exits with 1 when nothing matches, and 2 for wrong usage or a DIRECTORY that cannot be listed.
-- Usage: fino markdown-search.luau DIRECTORY WORD...
-- Replaces: `grep -rilw --include='*.md' WORD notes` (shell), which does not rank the files
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

if #argv < 2 then process.exit(ctx, 2, "usage: markdown-search.luau DIRECTORY WORD...") end
-- In a search, quotes make a word plain text. Without them, a sign such as - or * is part of the search language.
local words: {string} = {}
for index = 2, #argv do
    table.insert(words, '"' .. string.gsub(argv[index], '"', '""') .. '"')
end

local there, info = pcall(fs.metadata, ctx, argv[1] .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {argv[1]}`) end
local listed, files = pcall(fs.glob, ctx, argv[1], "**/*.md")
if not listed then process.exit(ctx, 2, `{string.match(tostring(files), "[^\n]+")}`) end

local found = sqlite.with_open(ctx, ":memory:", function(db)
    -- The porter tokenizer reduces English words to their stem.
    db:execute("CREATE VIRTUAL TABLE pages USING fts5(file UNINDEXED, body, tokenize = 'porter unicode61')")
    for _, file in files do
        local body = fs.read(ctx, file)
        if utf8.len(body) == nil then
            io.write_error_line(ctx, `{file}: skipped, because it is not UTF-8`)
        else
            db:execute("INSERT INTO pages VALUES (?, ?)", {file, body})
        end
    end
    -- snippet: column 1, marks around each match, dots where text is cut, at most 12 words.
    return sqlite.records(db:query([[
        SELECT file, snippet(pages, 1, '[', ']', '...', 12) AS part
        FROM pages WHERE pages MATCH ? ORDER BY rank, file LIMIT 10
    ]], {table.concat(words, " ")}))
end)
if #found == 0 then process.exit(ctx, 1) end
for _, page in found do
    -- One line, and no control characters, which a terminal acts on.
    local part = string.gsub(sqlite.text(page.part) or "", "[%s%c]+", " ")
    io.write_line(ctx, `{page.file}\n    {string.match(part, "^ ?(.-) ?$")}`)
end
