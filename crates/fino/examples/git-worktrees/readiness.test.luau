--!strict
local fsTypes = require("@fino/fs-types")
local process = require("@fino/process")
local test = require("@fino/test")
local readiness = require("./readiness")

local function worktree(path: string, flags: string): string
    return "worktree " .. path .. "\0HEAD " .. string.rep("a", 40) .. "\0detached\0" .. flags .. "\0"
end

return {
    ["checks both repository and checkout identity before reading status"] = function()
        local records = "worktree /main.git\0bare\0\0"
            .. worktree("/missing", "prunable gone\0")
            .. worktree("/alias/sub", "") .. worktree("/replaced", "")
            .. worktree("/moved", "") .. worktree("/dirty\ncheckout", "locked busy\0")
            .. worktree("/clean", "") .. worktree("/redirected", "")
            .. worktree("/linked-to-main", "") .. worktree("/large", "")
        local probes: {string} = {}
        local reads: {string} = {}
        local backlinks: {string} = {}
        local function run(argv: process.Args, opts: process.RunOptions?): process.RunResult
            if argv[1] == "/bin/pwd" then
                test.equal(argv[2], "-P")
                test.equal(assert(opts).cwd, "/main.git/worktrees/clean/../../../clean/")
                return {success = true, status = 0, stdout = "/clean\n",
                    ["stdin-bytes"] = 0, ["stdin-complete"] = true}
            end
            test.equal(argv[2], "--no-optional-locks")
            local options = assert(opts)
            local env = assert(options.env)
            local stdout = records
            local success = true
            if argv[3] == "rev-parse" then
                test.equal(options.cwd, "/main.git")
                test.equal(env.GIT_DIR, false)
                stdout = "/main.git\n"
            elseif argv[3] == "-C" then
                local path = argv[4]
                test.equal(options.cwd, "/main.git")
                test.equal(env.GIT_DIR, ".git")
                table.insert(probes, path)
                if path == "/moved" then
                    success = false
                end
                local top = if path == "/alias/sub" then "/alias" else path
                local common = if path == "/replaced" then "/replaced/.git" else "/main.git"
                local admin = if path == "/redirected" then "/main.git/worktrees/dirty"
                    elseif path == "/linked-to-main" then "/main.git"
                    elseif path == "/dirty\ncheckout" then "/main.git/worktrees/dirty"
                    else common .. "/worktrees" .. path
                stdout = top .. "\n" .. common .. "\n" .. admin .. "\n"
            elseif argv[5] == "status" then
                test.equal(argv[3], "-c")
                test.equal(argv[4], "core.fsmonitor=false")
                test.equal(env.GIT_DIR, ".git")
                local path = assert(options.cwd)
                table.insert(reads, path)
                stdout = if path == "/dirty\ncheckout" then "? a\0? b\0" else ""
            else
                test.equal(argv[3], "worktree")
                test.equal(env.GIT_DIR, false)
            end
            return {success = success, status = if success then 0 else 128, stdout = stdout,
                ["stdin-bytes"] = 0, ["stdin-complete"] = true}
        end
        local function metadata(path: string): fsTypes.Metadata?
            if path == "/main.git/worktrees/clean/../../../clean/" then
                return {kind = "directory", readonly = false}
            end
            return {kind = "file", readonly = false, size = if path:find("/large/", 1, true) then 65537 else 64}
        end
        local function readBounded(path: string, limit: number): string
            test.equal(limit, 65536)
            table.insert(backlinks, path)
            if path == "/main.git/worktrees/dirty/gitdir" then
                return "/dirty\ncheckout/.git\n"
            end
            test.equal(path, "/main.git/worktrees/clean/gitdir")
            return "../../../clean/.git\n"
        end
        local ctx = {process = {run = run}, fs = {metadata = metadata, read_bounded = readBounded}}
        local rows = readiness.scan(ctx, "/main.git")
        test.equal(table.concat(probes, ","), "/alias/sub,/replaced,/moved,/dirty\ncheckout,/clean,/redirected,/linked-to-main,/large")
        test.equal(table.concat(backlinks, ","), "/main.git/worktrees/dirty/gitdir,/main.git/worktrees/clean/gitdir,/main.git/worktrees/dirty/gitdir")
        test.equal(table.concat(reads, ","), "/dirty\ncheckout,/clean")
        test.equal(rows[1].health, "bare")
        test.equal(rows[2].health, "prunable")
        for i = 3, 5 do
            test.equal(rows[i].health, "unavailable")
            test.equal(rows[i].dirtyCount, nil)
        end
        test.equal(rows[6].worktree.lockReason, "busy")
        test.equal(rows[6].health, "dirty")
        test.equal(rows[6].dirtyCount, 2)
        test.equal(rows[7].health, "clean")
        test.equal(rows[7].dirtyCount, 0)
        for i = 8, 10 do
            test.equal(rows[i].health, "unavailable")
            test.equal(rows[i].dirtyCount, nil)
        end
    end,
}
