--!strict
local json = require("@fino/json")
local process = require("@fino/process")
local test = require("@fino/test")
local worktrees = require("./worktrees")

local oid = string.rep("abcd1234", 5)
local detached = "worktree /repo/link\0HEAD " .. oid .. "\0detached\0"

local function rejects(data: string, message: string)
    test.throws(function() worktrees.parse(data) end, message)
end

return {
    ["lists a bare source and linked worktrees in Git order"] = function()
        local rows = worktrees.parse("worktree /repo.git\0bare\0\0"
            .. "worktree /repo/two words\nhere\0HEAD " .. oid .. "\0branch refs/heads/topic/ui\0locked on\nloan\0\0"
            .. detached .. "prunable gitdir file points to non-existent location\0\0")
        test.equal(#rows, 3)
        test.equal(rows[1].kind, "bare")
        test.equal(rows[1].head, nil)
        test.equal(rows[2].path, "/repo/two words\nhere")
        test.equal(rows[2].kind, "branch")
        test.equal(rows[2].branch, "refs/heads/topic/ui")
        test.equal(rows[2].head, oid)
        test.equal(rows[2].locked, true)
        test.equal(rows[2].lockReason, "on\nloan")
        test.equal(rows[2].prunable, false)
        test.equal(rows[3].kind, "detached")
        test.equal(rows[3].branch, nil)
        test.equal(rows[3].head, oid)
        test.equal(rows[3].locked, false)
        test.equal(rows[3].prunable, true)
        test.equal(rows[3].pruneReason, "gitdir file points to non-existent location")
    end,

    ["keeps an unborn SHA-256 HEAD and flags without reasons"] = function()
        local zero = string.rep("0", 64)
        local unborn = worktrees.parse("worktree /new\0HEAD " .. zero .. "\0branch refs/heads/main\0\0")[1]
        test.equal(unborn.head, zero)
        test.equal(unborn.kind, "branch")
        local locked = worktrees.parse(detached .. "locked\0\0")[1]
        local stale = worktrees.parse(detached .. "prunable\0\0")[1]
        test.equal(locked.locked, true)
        test.equal(locked.lockReason, nil)
        test.equal(stale.prunable, true)
        test.equal(stale.pruneReason, nil)
    end,

    ["keeps path bytes that JSON cannot encode"] = function()
        local rows = worktrees.parse("worktree /raw\255\0bare\0\0")
        test.equal(rows[1].path, "/raw\255")
        test.throws(function() json.encode(rows) end, "json.encode")
    end,

    ["rejects malformed or incomplete records"] = function()
        rejects("worktree \0bare\0\0", "expected worktree path")
        rejects("worktree /x\0HEAD abcd\0detached\0\0", "full Git object ID")
        rejects("worktree /x\0HEAD " .. oid .. "\0\0", "expected branch or detached")
        rejects(detached .. "branch refs/heads/main\0\0", "unexpected")
        rejects(detached .. "locked\0locked again\0\0", "duplicate")
        rejects(detached .. "worktree /next\0bare\0\0", "unexpected")
        rejects(detached .. "locked partial", "unterminated")
        rejects(detached, "unterminated")
    end,

    ["passes the directory as cwd and reports Git failures"] = function()
        local function run(argv: process.Args, options: process.RunOptions?): process.RunResult
            test.equal(table.concat(argv, "\0"), "git\0--no-optional-locks\0worktree\0list\0--porcelain\0-z")
            test.equal(assert(options).cwd, "/my repo")
            return {success = false, status = 128, stderr = "not a repository",
                ["stdin-bytes"] = 0, ["stdin-complete"] = true}
        end
        local ctx: process.Context = {process = {run = run}}
        test.throws(function() worktrees.list(ctx, "/my repo") end, "128: not a repository")
    end,
}
