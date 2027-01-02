--!strict
-- fino: script
-- Run a command with the variables of a .env file.
-- Values can stand in single or double quotes, on one line. $NAME and \n in a value are kept as they are.
-- Add --stdin to pass standard input on. It is read to its end first and can have up to 16 MiB. Without it,
-- input has to be empty: Fino cannot tell a terminal from a pipe, so on a terminal add `< /dev/null`.
-- Exits with the status of COMMAND, and 2 for wrong usage, a mistake in ENV_FILE, input that cannot be
-- read or a COMMAND that cannot be run.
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
if #argv < 2 then process.exit(ctx, 2, "usage: load-env.luau [--stdin] ENV_FILE COMMAND [ARG ...]") end
local file, command = argv[1], table.move(argv, 2, #argv, 1, {})

local variables: {[string]: string | false} = {}
local read, lines = pcall(fs.read_lines, ctx, file)
if not read then process.exit(ctx, 2, `cannot read {file}`) end
for number, line in lines do
    -- Some editors start a file with a byte order mark.
    local text = string.gsub(string.gsub(line, "^\u{FEFF}", ""), "^%s*export%s+", "")
    if string.match(text, "^%s*$") or string.match(text, "^%s*#") then
        continue
    end
    local name, value = string.match(text, "^%s*([%a_][%w_]*)%s*=%s*(.-)%s*$")
    if name == nil or value == nil then
        process.exit(ctx, 2, `{file}:{number}: expected NAME=VALUE`)
        return -- so that the checker knows that the values below are not nil
    end
    local quote = string.match(value, "^[\"']")
    if quote then
        -- Only a comment may follow the closing quote. The # added here stands for the end of the line.
        local inner = string.match(value .. "#", `^{quote}([^{quote}]*){quote}%s*#`)
        variables[name] = inner or process.exit(ctx, 2, `{file}:{number}: {name} needs a closing quote at the end`)
    else
        -- A # starts a comment only after a space, so that URL#part keeps its end.
        variables[name] = string.gsub(string.gsub(value, "^#.*$", ""), "%s+#.*$", "")
    end
end

local input = ""
if pass then
    local got, all = pcall(function() return io.read_all(ctx) end)
    if not got then process.exit(ctx, 2, "cannot read stdin, which can hold 16 MiB at most") end
    input = all
else
    -- A program cannot share the script's input. Input that is still open can bring data later, so refuse it too.
    local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
    if not ended or first ~= nil then
        process.exit(ctx, 2, `standard input is not empty: add --stdin to pass it on to {command[1]}, or < /dev/null for none`)
    end
end
local ran, result = pcall(function()
    return process.run(ctx, command, {env = variables, input = input, stdout = "inherit", stderr = "inherit"})
end)
if not ran then process.exit(ctx, 2, `cannot run {command[1]}`) end
if not result.success then
    process.exit(ctx, result.status, `{command[1]} failed with status {result.status}`)
end
