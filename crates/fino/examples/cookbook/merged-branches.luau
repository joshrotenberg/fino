--!strict
-- fino: script
-- List local branches already merged into a base branch, and delete them on request.
-- It keeps main, master, the base itself, the local branch of a remote base, and what is checked out.
-- A base given as a commit id names no branch, so no other branch is kept for it.
-- Exits with 1 when git keeps a branch that should be deleted, and 2 for wrong usage or when git fails.
-- Usage: fino merged-branches.luau [--delete] [BASE]
-- Replaces: `git branch --merged main | grep -vE '^[*+]|main' | xargs git branch -d` (shell)
local cli = require("@fino/cli")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "merged-branches",
    arguments = {base = cli.string({default = "main", help = "The branch they are merged into"})},
    options = {delete = cli.flag({help = "Delete the branches, not only list them"})},
})
local delete, base = args.delete, args.base

local function git(...: string): string
    local command = {"git", ...}
    local result = process.run(ctx, command)
    if not result.success then
        process.exit(ctx, 2, `{table.concat(command, " ")} failed: {string.match(result.stderr or "", "[^\n]*")}`)
    end
    return result.stdout or ""
end

-- Git accepts many spellings of a base: trunk, refs/heads/trunk, origin/trunk, @{upstream}, trunk~0.
local named = string.gsub(string.gsub(base, "[~^].*$", ""), "@{%d.*}$", "")
local ref = string.gsub(git("rev-parse", "--symbolic-full-name", named), "%s+$", "")
local branch = string.match(ref, "^refs/heads/(.+)$") or string.match(ref, "^refs/remotes/[^/]+/(.+)$")
local keep = {main = true, master = true, [named] = true, [branch or named] = true}
keep[string.match(base, "^(.-)@{") or named] = true
-- worktreepath is set for a branch that is checked out here or in another worktree.
local format = "--format=%(refname:lstrip=2)%09%(committerdate:short)%09%(worktreepath)"
local count = 0
local refused: {string} = {}
for _, line in string.split(git("for-each-ref", `--merged={base}`, format, "refs/heads"), "\n") do
    local fields = string.split(line, "\t")
    local name, date, worktree = fields[1], fields[2], fields[3]
    if worktree ~= "" or keep[name] then
        continue
    end
    count += 1
    -- Without --force, git keeps a branch that is not merged into its upstream or into HEAD.
    if delete and not process.run(ctx, {"git", "branch", "--delete", name}).success then
        table.insert(refused, name)
    else
        io.write_line(ctx, `{if delete then "deleted " else ""}{name} ({date})`)
    end
end
if #refused > 0 then
    process.exit(ctx, 1, `git kept {table.concat(refused, ", ")}: not merged into the upstream or into HEAD`)
elseif count == 0 then
    io.write_line(ctx, `no merged branches to delete`)
end
