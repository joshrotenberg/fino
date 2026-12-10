--!strict
local summary = require("../file-summary/main.luau")
local fs = require("@fino/fs-types")

type Args = {file: string}

return {
    tool = {
        name = "file_summary",
        description = "Count bytes, lines, and words in one file in the configured directory.",
        input = {
            type = "object",
            properties = {file = {type = "string", minLength = 1}},
            required = {"file"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {
                file = {type = "string"},
                bytes = {type = "integer", minimum = 0},
                lines = {type = "integer", minimum = 0},
                words = {type = "integer", minimum = 0},
            },
            required = {"file", "bytes", "lines", "words"},
            additionalProperties = false,
        },
    },
    run = function(args: Args, ctx: fs.Context)
        return summary.count(ctx.fs.read(args.file), args.file)
    end,
}
