--!strict
local io = require("@fino/io")
local json = require("@fino/json")
local worktrees = require("./worktrees")

local function main(ctx: worktrees.Context, argv: worktrees.Args): worktrees.Inventory
    assert(#argv <= 1, "expected at most one Git repository directory")
    local rows = worktrees.list(ctx, argv[1] or ".")
    io["write-line"](ctx, json.encode(rows))
    return rows
end

return {main = main, tasks = {worktrees = main}}
