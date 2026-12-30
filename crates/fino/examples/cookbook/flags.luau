--!strict
-- fino: script
-- Parse flags and positional arguments, and print help.
-- Usage: fino flags.luau [--shout] [--times N] NAME
-- Replaces: the `argparse` preamble of a Python script
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: flags.luau [--shout] [--times N] NAME"
local shout = false
local times = 1
local names: {string} = {}

local index = 1
while index <= #argv do
    local argument = argv[index]
    if argument == "--help" or argument == "-h" then
        io.write_line(ctx, usage)
        return
    elseif argument == "--shout" then
        shout = true
    elseif argument == "--times" then
        index += 1
        times = tonumber(argv[index]) or -1
        if times < 0 or times % 1 ~= 0 or times == math.huge then
            process.exit(ctx, 2, "--times needs a non-negative whole number\n" .. usage)
        end
    elseif string.sub(argument, 1, 1) == "-" then
        process.exit(ctx, 2, "unknown option " .. argument .. "\n" .. usage)
    else
        table.insert(names, argument)
    end
    index += 1
end
if #names ~= 1 then
    process.exit(ctx, 2, usage)
end

local greeting = "hello, " .. names[1]
if shout then
    greeting = string.upper(greeting)
end
for _ = 1, times do
    io.write_line(ctx, greeting)
end
