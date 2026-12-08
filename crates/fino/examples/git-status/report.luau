--!strict
local status = require("./status")
local array = require("@fino/array")
local io = require("@fino/io")

local function main(ctx: status.Context, argv: status.Args)
    assert(#argv <= 1, "expected at most one Git working directory")
    local groups: status.Groups = {}
    local workspace = {root = argv[1] or ".", groups = groups}

    function workspace.refresh()
        local stdout = status.read(ctx, workspace.root)
        local rows = status.parse(stdout)
        workspace.groups = array["group-by"](status.directory, rows)
        return workspace
    end

    function workspace.format(): string
        return status.format(workspace.groups)
    end

    workspace.refresh()
    io["write-line"](ctx, workspace.format())
    return workspace
end

return {main = main, tasks = {status = main}}
