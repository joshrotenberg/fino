-- Unpacked pesde 4x8matrix/cli_builder 0.2.1 is beside the probe in cli-builder/.
local b = require("./cli-builder/src")
local process = require("@lune/process")
local summary = b.command.new():setName("file-summary")
    :addArgument(b.argument.new():setName("directory"):setRequired(true):build())
    :addOption(b.option.new():setName("recursive"):addAlias("r"):build())
    :addOption(b.option.new():setName("format"):setType("string"):setChoices({"text", "csv"}):setDefaultValue("text"):build())
    :setCallback(function(ctx)
        print(string.format("%s %s %s", ctx.commandArguments.directory, tostring(ctx.commandOptions.recursive), ctx.commandOptions.format))
    end):build()
local problem: string? = nil
local replay = b.command.new():setName("replay")
    :addArgument(b.argument.new():setName("database"):setRequired(true):build())
    :addOption(b.option.new():setName("limit"):setType("string"):setDefaultValue("10"):build())
    :setCallback(function(ctx)
        local token = ctx.commandOptions.limit
        local n = if type(token) == "string" and token:match("^%d+$") then tonumber(token) else nil
        if not n or n < 1 or n > 2^53 - 1 then
            problem = "error: --limit expects a positive integer"
            return
        end
        print(string.format("%s %d", ctx.commandArguments.database, n))
    end):build()
local app = b.cli.new():setName("probe"):addCommand(summary)
    :addCommand(b.command.new():setName("journal"):setCallback(function() problem = "error: expected journal replay" end):addSubCommand(replay):build())
app:configure({ansiColorEnabled = false, completions = false, output = print})
local status = app:run(process.args)
if problem then print(problem) end
print("status", if problem then 2 else status)
