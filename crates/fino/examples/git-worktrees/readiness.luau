--!strict
local fs = require("@fino/fs")
local fsTypes = require("@fino/fs-types")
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

type LinkContext = fsTypes.MetadataContext & fsTypes.BoundedReadContext
type ScanContext = process.Context & LinkContext

local GITDIR_LIMIT = 65_536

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

local function pointsBack(ctx: ScanContext, admin: string, path: string): boolean
    local file = admin .. "/gitdir"
    local info = fs.metadata(ctx, file)
    if not info or info.kind ~= "file" or (info.size or 0) > GITDIR_LIMIT then
        return false
    end

    local target = fs.read_bounded(ctx, file, GITDIR_LIMIT):gsub("\r?\n$", "")
    if target:sub(-5) ~= "/.git" or target:find("\0", 1, true) then
        return false
    end
    if target == path .. "/.git" then
        return true
    end

    -- Relative backlinks are relative to the private Git directory.
    local parent = target:sub(1, -5)
    if parent:sub(1, 1) ~= "/" then
        parent = admin .. "/" .. parent
    end
    local directory = fs.metadata(ctx, parent)
    if not directory or directory.kind ~= "directory" then
        return false
    end
    local result = process.run(ctx, {"/bin/pwd", "-P"}, {cwd = parent})
    return result.success and result.stdout == path .. "\n"
end

local function sameCheckout(ctx: ScanContext, pinned: process.Context, root: string, path: string,
    commonDir: string, isMain: boolean): boolean
    local result = process.run(pinned, {
        "git", "--no-optional-locks", "-C", path, "rev-parse",
        "--path-format=absolute", "--show-toplevel", "--git-common-dir", "--absolute-git-dir",
    }, {cwd = root})

    -- Compare the entire prefix without splitting on newlines in paths.
    local prefix = path .. "\n" .. commonDir
    local out = result.stdout
    if not result.success or not out or out:sub(1, #prefix) ~= prefix or out:sub(-1) ~= "\n" then
        return false
    end

    local suffix = out:sub(#prefix + 1)
    if isMain then
        return suffix == commonDir
    end

    local admin = suffix:sub(1, -2)
    local base = commonDir:sub(1, -2) .. "/worktrees/"
    local id = admin:sub(#base + 1)
    return admin:sub(1, #base) == base and id ~= "" and id ~= "." and id ~= ".."
        and not id:find("/", 1, true) and pointsBack(ctx, admin, path)
end

local function scan(ctx: ScanContext, root: string): {Row}
    local git = onDisk(ctx, false)
    local pinned = onDisk(ctx, true)
    local inventory = worktrees.list(git, root)
    local identity = process.run(git,
        {"git", "--no-optional-locks", "rev-parse", "--path-format=absolute", "--git-common-dir"},
        {cwd = root}
    )
    assert(identity.success, "git rev-parse failed: " .. (identity.stderr or ""))
    local commonDir = assert(identity.stdout, "git common directory was not captured")
    assert(commonDir:sub(1, 1) == "/" and commonDir:sub(-1) == "\n", "invalid Git common directory")
    local result: {Row} = {}
    for index, tree in ipairs(inventory) do
        local row: Row = {worktree = tree, health = "unavailable"}
        if tree.kind == "bare" then
            row.health = "bare"
        elseif tree.prunable then
            row.health = "prunable"
        elseif sameCheckout(ctx, pinned, root, tree.path, commonDir, index == 1) then
            local changes = status.parse(status.read(pinned, tree.path))
            row.dirtyCount = #changes
            row.health = if #changes == 0 then "clean" else "dirty"
        end
        table.insert(result, row)
    end
    return result
end

local function main(ctx: worktrees.Context & LinkContext, argv: worktrees.Args): {Row}
    assert(#argv <= 1, "expected at most one Git repository directory")
    local rows = scan(ctx, argv[1] or ".")
    io["write-line"](ctx, json.encode(rows))
    return rows
end

return {main = main, scan = scan}
