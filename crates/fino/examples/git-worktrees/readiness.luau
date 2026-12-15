--!strict
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local worktrees = require("./worktrees")
local status = require("../git-status/status")

export type Health = "clean" | "dirty" | "bare" | "prunable" | "unavailable"
export type Row = {
    worktree: worktrees.Worktree,
    health: Health,
    dirtyCount: number?,
}

local function onDisk(ctx: process.Context, pinGitDir: boolean): process.Context
    local function run(argv: process.Args, opts: process.RunOptions?): process.RunResult
        local options: process.RunOptions = if opts then table.clone(opts) else {}
        options.env = {
            GIT_DIR = if pinGitDir then ".git" else false,
            GIT_COMMON_DIR = false,
            GIT_INDEX_FILE = false,
            GIT_WORK_TREE = false,
            GIT_NO_LAZY_FETCH = "1",
        }
        local command: process.Args = if argv[3] == "status"
            then {"git", "--no-optional-locks", "-c", "core.fsmonitor=false", table.unpack(argv, 3)}
            else argv
        return process.run(ctx, command, options)
    end
    return {process = {run = run}}
end

local function sameCheckout(pinned: process.Context, root: string, path: string, commonDir: string): boolean
    local result = process.run(pinned, {
        "git", "--no-optional-locks", "-C", path, "rev-parse",
        "--path-format=absolute", "--show-toplevel", "--git-common-dir",
    }, {cwd = root})
    -- Compare the complete output without splitting on newlines in paths.
    return result.success and result.stdout == path .. "\n" .. commonDir
end

local function scan(ctx: process.Context, root: string): {Row}
    local git = onDisk(ctx, false)
    local pinned = onDisk(ctx, true)
    local inventory = worktrees.list(git, root)
    local identity = process.run(git,
        {"git", "--no-optional-locks", "rev-parse", "--path-format=absolute", "--git-common-dir"},
        {cwd = root}
    )
    assert(identity.success, "git rev-parse failed: " .. (identity.stderr or ""))
    local commonDir = assert(identity.stdout, "git common directory was not captured")
    local result: {Row} = {}
    for _, tree in ipairs(inventory) do
        local row: Row = {worktree = tree, health = "unavailable"}
        if tree.kind == "bare" then
            row.health = "bare"
        elseif tree.prunable then
            row.health = "prunable"
        elseif sameCheckout(pinned, root, tree.path, commonDir) then
            local changes = status.parse(status.read(pinned, tree.path))
            row.dirtyCount = #changes
            row.health = if #changes == 0 then "clean" else "dirty"
        end
        table.insert(result, row)
    end
    return result
end

local function main(ctx: worktrees.Context, argv: worktrees.Args): {Row}
    assert(#argv <= 1, "expected at most one Git repository directory")
    local rows = scan(ctx, argv[1] or ".")
    io["write-line"](ctx, json.encode(rows))
    return rows
end

return {main = main, scan = scan}
