--!strict
local files = require("./tool")
local fs = require("@fino/fs-types")
local json = require("@fino/json")

type Args = {files: {string}, include_note: boolean?}

return {
    tool = {
        name = "batch_summary",
        description = "Summarize several files in the configured directory, in input order.",
        input = {
            type = "object",
            properties = {
                files = {type = "array", items = {type = "string", minLength = 1}, maxItems = 64},
                include_note = {type = "boolean"},
            },
            required = {"files"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {
                rows = {type = "array", items = files.tool.output},
                note = {type = "string"},
            },
            required = {"rows"},
            additionalProperties = false,
        },
    },
    run = function(args: Args, ctx: fs.Context)
        local rows = {}
        for index, file in args.files do
            rows[index] = files.run({file = file}, ctx)
        end
        return {rows = json.array(rows), note = if args.include_note then "input order" else nil}
    end,
}
