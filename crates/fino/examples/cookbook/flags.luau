--!strict
-- fino: script
-- Read options and an argument, and print help and errors.
-- Usage: fino flags.luau [--shout] [--times N] [--style STYLE] NAME
-- Replaces: the `argparse` preamble of a Python script
local cli = require("@fino/cli")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "flags",
    about = "Greet someone.",
    arguments = {name = cli.string({help = "Who to greet"})},
    options = {
        shout = cli.flag({short = "s", help = "Use capitals"}),
        times = cli.integer({short = "n", default = 1, help = "How often"}),
        style = cli.choice({plain = "hello, NAME", formal = "Good day, NAME."}, {default = "plain", help = "What to say"}),
    },
})
if args.times < 0 then
    process.exit(ctx, 2, `--times must be a whole number from 0, not {args.times}`)
end

local greeting = if args.style == "formal" then `Good day, {args.name}.` else `hello, {args.name}`
if args.shout then
    greeting = string.upper(greeting)
end
for _ = 1, args.times do
    io.write_line(ctx, greeting)
end
