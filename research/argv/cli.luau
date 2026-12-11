--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local commands = require("./commands")
local ctx, argv = host.arguments(...)
local args = commands.parse(argv)
if args.kind == "file" then
    io["write-line"](ctx, string.format("%s %s %s", args.directory, tostring(args.recursive), args.format))
elseif args.kind == "replay" then
    local limit: number = args.limit
    io["write-line"](ctx, string.format("%s %d", args.database, limit))
elseif args.kind == "help" then
    io["write-line"](ctx, args.text)
else
    io["write-error-line"](ctx, args.text)
end
return args
