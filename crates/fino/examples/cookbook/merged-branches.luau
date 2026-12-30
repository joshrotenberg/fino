--!strict
-- fino: script
-- List local branches already merged into a base branch, and delete them on request.
-- Usage: fino merged-branches.luau [--delete] [BASE]
-- Replaces: `git branch --merged main | grep -v main | xargs git branch -d` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local delete = argv[1] == "--delete"
local base = argv[if delete then 2 else 1] or "main"

local function git(...: string): string
    local command = {"git", ...}
    local result = process.run(ctx, command)
    if not result.success then
        error(`{table.concat(command, " ")} failed: {result.stderr}`)
    end
    return result.stdout or ""
end

-- %(worktreepath) is set for a branch that is checked out here or in another worktree.
local format = "--format=%(refname:short)%09%(committerdate:short)%09%(worktreepath)"
local count = 0
for _, line in string.split(git("branch", "--merged", base, format), "\n") do
    local fields = string.split(line, "\t")
    local name, date, worktree = fields[1], fields[2], fields[3]
    if worktree == "" and name ~= base then
        count += 1
        if delete then
            git("branch", "--delete", "--force", name)
        end
        io.write_line(ctx, `{if delete then "deleted " else ""}{name} ({date})`)
    end
end
if count == 0 then
    io.write_line(ctx, `no merged branches to delete`)
end
