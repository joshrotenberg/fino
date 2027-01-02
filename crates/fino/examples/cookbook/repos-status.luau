--!strict
-- fino: script
-- Show the branch, changed files and unpushed commits of each repository in a directory.
-- It does not fetch, so "behind" is as old as the last fetch.
-- Exits with 1 when there is no repository or one is damaged, and 2 when DIRECTORY cannot be listed.
-- Usage: fino repos-status.luau [DIRECTORY]
-- Replaces: `for d in ~/src/*/; do echo "$d"; git -C "$d" status -sb; done` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local directory = argv[1] or "."
local count, broken = 0, 0
local listed, entries = pcall(fs.list, ctx, directory)
if not listed then process.exit(ctx, 2, `cannot list {directory}`) end
for _, entry in entries do
    local repository = path.join(ctx, directory, entry.name)
    -- .git is a file in a linked worktree, so test only that it exists.
    if entry.kind ~= "directory" or fs.metadata(ctx, path.join(ctx, repository, ".git")) == nil then
        continue
    end
    count += 1
    -- Name .git, or Git shows the repository around a damaged one.
    local result = process.run(ctx, {"git", "-C", repository, "--git-dir=.git", "status", "--porcelain=v2", "--branch"},
        {max_output = 16 * 1024 * 1024})
    if not result.success then
        -- One damaged repository must not hide the others.
        broken += 1
        io.write_line(ctx, `{string.format("%-24s", entry.name)} {string.split(result.stderr or "", "\n")[1]}`)
        continue
    end
    local branch, changed = "", 0
    local ahead: string?, behind: string? = nil, nil
    for _, line in string.split(result.stdout or "", "\n") do
        if string.sub(line, 1, 2) ~= "# " then
            changed += if line == "" then 0 else 1
        elseif string.match(line, "^# branch%.head ") then
            branch = string.sub(line, #"# branch.head " + 1)
        elseif string.match(line, "^# branch%.ab ") then
            ahead, behind = string.match(line, "%+(%d+) %-(%d+)$")
        end
    end

    local notes: {string} = {}
    if changed > 0 then
        table.insert(notes, `{changed} changed`)
    end
    if ahead == nil then
        table.insert(notes, "no upstream")
    elseif ahead ~= "0" then
        table.insert(notes, `{ahead} to push`)
    end
    if behind ~= nil and behind ~= "0" then
        table.insert(notes, `{behind} behind`)
    end
    local summary = if #notes == 0 then "clean" else table.concat(notes, ", ")
    io.write_line(ctx, string.format("%-24s %-20s %s", entry.name, branch, summary))
end
if count == 0 then
    process.exit(ctx, 1, `no Git repositories in {directory}`)
elseif broken > 0 then
    process.exit(ctx, 1, `git status failed in {broken} of {count} repositories`)
end
