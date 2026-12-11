--!strict
local host = require("@fino/host")
local codex = require("./codex-exercise")
local claude = require("./claude-exercise")

local function main(ctx: host.Context, args: host.Args)
    local python, root = args[1], args[2]
    print(codex.exercise(ctx, {python, root .. "/codex"}))
    print(claude.exercise(ctx, {python, root .. "/claude"}))
end

return {main = main}
