--!strict
local env = require("@fino/env")
local envTypes = require("@fino/env-types")
local fs = require("@fino/fs")
local fsTypes = require("@fino/fs-types")
local io = require("@fino/io")
local ioTypes = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")

type Context = process.Context & envTypes.Context & fsTypes.BoundedReadContext & ioTypes.ByteInputContext & ioTypes.OutputContext

local maxPrompt = 1024 * 1024
local gitEnv: {[string]: string | false} = {
    GIT_DIR = false, GIT_WORK_TREE = false, GIT_INDEX_FILE = false, GIT_COMMON_DIR = false,
    GIT_OPTIONAL_LOCKS = "0",
}

local function checked(result: process.RunResult, operation: string): string
    assert(result.success, ("%s failed (status %d, signal %s): %s"):format(
        operation, result.status, tostring(result.signal), result.stderr or ""))
    return assert(result.stdout)
end

local function git(ctx: Context, cwd: string, ...: string): string
    return checked(process.run(ctx, {"git", "--no-pager", "-c", "core.fsmonitor=false", ...}, {
        cwd = cwd, env = gitEnv, ["timeout-ms"] = 10_000, ["max-output"] = 1024 * 1024,
    }), "Git checkout check")
end

local function readPrompt(ctx: Context, source: string): string
    if source ~= "-" then
        return fs.read_bounded(ctx, source, maxPrompt)
    end
    local parts = {}
    local size = 0
    while true do
        local chunk = io.read(ctx, 8192)
        if chunk == nil then
            return table.concat(parts)
        end
        size += #chunk
        assert(size <= maxPrompt, "prompt exceeds 1 MiB")
        table.insert(parts, chunk)
    end
end

local function completedThread(stdout: string): string
    local threadId: string? = nil
    local started = false
    local last: unknown = nil
    assert(stdout:sub(-1) == "\n", "incomplete Codex JSONL")
    for line in stdout:gmatch("[^\n]+") do
        local value = json.decode(line)
        assert(type(value) == "table" and not json.is_array(value), "expected a Codex event object")
        local event = value :: {[string]: unknown}
        assert(type(event.type) == "string", "Codex event lacks a type")
        assert(last ~= "turn.completed" and event.type ~= "turn.failed" and event.type ~= "error",
            "Codex did not report exactly one successful turn")
        if event.type == "thread.started" then
            local id = event.thread_id
            assert(threadId == nil and type(id) == "string" and id ~= "", "expected one Codex thread ID")
            threadId = id
        elseif event.type == "turn.started" then
            assert(threadId and not started, "expected one Codex turn start")
            started = true
        end
        last = event.type
    end
    assert(started and last == "turn.completed", "Codex turn did not complete")
    return assert(threadId)
end

local function main(ctx: Context, args: {string})
    assert(#args == 3 or #args == 4, "usage: fino main.luau CHECKOUT PROFILE PROMPT_FILE_OR_- [TIMEOUT_MS]")
    local checkout, profile = args[1], args[2]
    assert(checkout:sub(1, 1) == "/", "checkout must be an absolute path")
    assert(profile:match("^[%w_%-]+$"), "expected an existing named profile (letters, digits, underscores, hyphens)")
    local timeout = if args[4] then tonumber(args[4]) else 480_000
    assert(timeout and timeout >= 1 and timeout <= 480_000 and timeout % 1 == 0,
        "timeout must be an integer from 1 to 480000 milliseconds")
    for _, directory in string.split(env.get(ctx, "PATH") or "", ":") do
        assert(directory:sub(1, 1) == "/", "PATH must contain only absolute directories")
    end
    local prompt = readPrompt(ctx, args[3])
    assert(prompt:find("%S"), "prompt must contain text")
    assert(git(ctx, checkout, "rev-parse", "--show-prefix") == "\n", "expected the worktree root")
    local root = git(ctx, checkout, "rev-parse", "--show-toplevel"):gsub("\n$", "")
    assert(git(ctx, root, "rev-parse", "--path-format=absolute", "--git-dir")
        ~= git(ctx, root, "rev-parse", "--path-format=absolute", "--git-common-dir"),
        "expected a separate linked Git worktree")
    assert(git(ctx, root, "status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=none") == "",
        "implementation checkout must be clean")

    local result = process.run(ctx, {
        "codex", "--ask-for-approval", "never", "exec", "-c", 'approval_policy="never"',
        "--ignore-rules", "--strict-config", "-c", "default_permissions=" .. json.encode(profile),
        "-c", 'web_search="disabled"', "--disable", "multi_agent", "--disable", "multi_agent_v2",
        "--disable", "apps", "--disable", "plugins", "--disable", "hooks", "--cd", root, "--json", "--color", "never", "-",
    }, {
        cwd = root, input = prompt, env = gitEnv, ["timeout-ms"] = timeout, ["max-output"] = 8 * 1024 * 1024,
    })
    local stdout = checked(result, "Codex exec")
    assert(result["stdin-complete"], "incomplete Codex prompt transfer")
    io["write-line"](ctx, json.encode({
        checkout = root, requested_profile = profile, thread_id = completedThread(stdout), status = "completed",
    }))
end

return {main = main}
