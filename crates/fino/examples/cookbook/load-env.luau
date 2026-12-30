--!strict
-- fino: script
-- Run a command with the variables of a .env file.
-- Values can stand in single or double quotes, on one line. $NAME and \n in a value are kept as they are.
-- Add --stdin to pass standard input on. It is read to its end first and can have up to 16 MiB. Without it,
-- input has to be empty: Fino cannot tell a terminal from a pipe, so on a terminal add `< /dev/null`.
-- Usage: fino load-env.luau [--stdin] ENV_FILE COMMAND [ARG ...]
-- Replaces: `set -a; . ./.env; set +a; npm start` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local pass = argv[1] == "--stdin"
argv = if pass then table.move(argv, 2, #argv, 1, {}) else argv
assert(#argv >= 2, "usage: load-env.luau [--stdin] ENV_FILE COMMAND [ARG ...]")
local file, command = argv[1], table.move(argv, 2, #argv, 1, {})

local variables: {[string]: string | false} = {}
for number, line in fs.read_lines(ctx, file) do
    -- Some editors start a file with a byte order mark.
    local text = string.gsub(string.gsub(line, "^\u{FEFF}", ""), "^%s*export%s+", "")
    if string.match(text, "^%s*$") or string.match(text, "^%s*#") then
        continue
    end
    local name, value = string.match(text, "^%s*([%a_][%w_]*)%s*=%s*(.-)%s*$")
    if name == nil or value == nil then
        error(`{file}:{number}: expected NAME=VALUE`, 0)
    end
    local quote = string.match(value, "^[\"']")
    if quote then
        -- Only a comment may follow the closing quote. The # added here stands for the end of the line.
        local inner = string.match(value .. "#", `^{quote}([^{quote}]*){quote}%s*#`)
        variables[name] = inner or error(`{file}:{number}: {name} needs a closing quote at the end`, 0)
    else
        -- A # starts a comment only after a space, so that URL#part keeps its end.
        variables[name] = string.gsub(string.gsub(value, "^#.*$", ""), "%s+#.*$", "")
    end
end

local input: {string} = {}
if pass then
    for part in function() return io.read(ctx, 16384) end do
        table.insert(input, part)
    end
else
    -- A program cannot share the script's input. Input that is still open can bring data later, so refuse it too.
    local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
    if not ended or first ~= nil then
        error(`standard input is not empty: add --stdin to pass it on to {command[1]}, or < /dev/null for none`, 0)
    end
end
local result = process.run(ctx, command, {env = variables, input = table.concat(input),
    stdout = "inherit", stderr = "inherit"})
if not result.success then
    error(`{command[1]} failed with status {result.status}`, 0)
end
