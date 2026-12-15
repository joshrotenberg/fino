--!strict
local io = require("@fino/io-types")
local process = require("@fino/process")

export type Context = io.OutputContext & process.Context
export type Args = process.Args
export type Worktree = {
    path: string,
    kind: "branch" | "detached" | "bare",
    head: string?,
    branch: string?,
    locked: boolean,
    lockReason: string?,
    prunable: boolean,
    pruneReason: string?,
}
export type Inventory = {Worktree}

local function parse(data: string): Inventory
    -- Each attribute ends in NUL. An empty attribute ends the record.
    assert(data:sub(-2) == "\0\0", "unterminated worktree record")
    local fields = data:split("\0")
    local rows: Inventory = {}
    local i = 1
    while i < #fields do
        local path = assert(fields[i]:match("^worktree (.+)$"), "expected worktree path")
        local row: Worktree = {path = path, kind = "bare", locked = false, prunable = false}
        local state = fields[i + 1]
        i += 2
        if state ~= "bare" then
            local head = assert(state:match("^HEAD (%x+)$"), "expected HEAD or bare")
            assert(#head == 40 or #head == 64, "expected full Git object ID")
            row.head = head
            if fields[i] == "detached" then
                row.kind = "detached"
            else
                row.kind = "branch"
                row.branch = assert(fields[i]:match("^branch (refs/heads/%S+)$"), "expected branch or detached")
            end
            i += 1
        end

        while fields[i] ~= "" do
            local name, reason = fields[i]:match("^(%a+) (.+)$")
            local flag = name or fields[i]
            if flag == "locked" and not row.locked then
                row.locked, row.lockReason = true, reason
            elseif flag == "prunable" and not row.prunable then
                row.prunable, row.pruneReason = true, reason
            else
                error("unexpected or duplicate worktree attribute")
            end
            i += 1
        end
        table.insert(rows, row)
        i += 1
    end
    return rows
end

local function list(ctx: process.Context, root: string): Inventory
    local result = process.run(
        ctx,
        {"git", "--no-optional-locks", "worktree", "list", "--porcelain", "-z"},
        {cwd = root, stdout = "capture", stderr = "capture"}
    )
    if not result.success then
        error("git worktree list exited " .. result.status .. ": " .. (result.stderr or ""))
    end
    local stdout = assert(result.stdout, "git worktree list output was not captured")
    return parse(stdout)
end

return {parse = parse, list = list}
