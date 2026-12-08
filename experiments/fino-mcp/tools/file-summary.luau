--!strict
local summary = require("./summary")

return {
    tool = {
        name = "file_summary_luau",
        description = summary.description,
        input = summary.input,
        output = summary.output,
    },
    run = function(args: summary.Args, ctx: summary.Context): summary.Row
        return summary.count(ctx.fs.read(args.file), args.file)
    end,
}
