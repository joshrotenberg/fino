--!strict
-- fino: script
-- Print commits, added lines and removed lines for each author, most commits first.
-- Merges are left out. A .mailmap file joins the names of one person.
-- Exits with 1 when Git fails, such as for a REVISION_RANGE that does not exist.
-- Usage: fino git-authors.luau [REVISION_RANGE]
-- Replaces: `git shortlog -sn --no-merges HEAD` and `git log --numstat | awk` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local range = argv[1] or "HEAD"
-- NUL marks an author line, because a file name cannot contain one.
local command = {"git", "log", "--no-merges", "--no-show-signature", "--numstat", "--format=%x00%aN", range, "--"}
-- 16 MiB is the most that Fino captures. A longer history needs a REVISION_RANGE.
local result = process.run(ctx, command, {max_output = 16 * 1024 * 1024})
if not result.success then
    process.exit(ctx, 1, `git log failed: {string.match(result.stderr or "", "[^\n]*")}`)
end

type Author = {name: string, commits: number, added: number, removed: number}
local by_name: {[string]: Author} = {}
local authors: {Author} = {}
local author: Author? = nil
for _, line in string.split(result.stdout or "", "\n") do
    if string.sub(line, 1, 1) == "\0" then
        local name = string.sub(line, 2)
        local current = by_name[name]
        if current == nil then
            current = {name = name, commits = 0, added = 0, removed = 0}
            by_name[name] = current
            table.insert(authors, current)
        end
        current.commits += 1
        author = current
    elseif author then
        -- A binary file has "-" for both numbers and does not match.
        local added, removed = string.match(line, "^(%d+)\t(%d+)\t")
        author.added += tonumber(added) or 0
        author.removed += tonumber(removed) or 0
    end
end

table.sort(authors, function(a: Author, b: Author): boolean
    if a.commits ~= b.commits then
        return a.commits > b.commits
    end
    return a.name < b.name
end)
io.write_line(ctx, "commits    added  removed  author")
for _, entry in authors do
    io.write_line(ctx, string.format("%7d %8d %8d  %s", entry.commits, entry.added, entry.removed, entry.name))
end
