--!strict
-- fino: script
-- Run a command with the variables of a .env file.
-- Values can stand in single or double quotes, on one line. $NAME and \n in a value are kept as they are.
-- Add --stdin to pass standard input on. It is read to its end first and can have up to 16 MiB.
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
local file = argv[1]
local command = table.move(argv, 2, #argv, 1, {})

local variables: {[string]: string | false} = {}
for number, line in fs.read_lines(ctx, file) do
    -- Some editors start a file with a byte order mark.
    local text = string.gsub(string.gsub(line, "^\u{FEFF}", ""), "^%s*export%s+", "")
    if string.match(text, "^%s*$") or string.match(text, "^%s*#") then
        continue
    end
    local name, value = string.match(text, "^%s*([%a_][%w_]*)%s*=%s*(.-)%s*$")
    assert(name and value, `{file}:{number}: expected NAME=VALUE`)
    local quote = string.match(value, "^[\"']")
    if quote then
        -- Only a comment may follow the closing quote.
        local inner, after = string.match(value, `^{quote}([^{quote}]*){quote}%s*(.*)$`)
        local closed = inner and (after == "" or string.sub(after or "", 1, 1) == "#")
        assert(closed, `{file}:{number}: {name} needs a closing quote at the end`)
        variables[name] = inner
    else
        -- A # starts a comment only after a space, so that URL#part keeps its end.
        variables[name] = string.gsub(string.gsub(value, "^#.*$", ""), "%s+#.*$", "")
    end
end

local input = ""
if pass then
    local parts: {string} = {}
    for part in function() return io.read(ctx, 16384) end do
        table.insert(parts, part)
    end
    input = table.concat(parts)
else
    -- A program cannot share the script's input. Refuse waiting input, so that none gets lost unseen.
    local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
    if not ended then
        io.write_error_line(ctx, `{command[1]} gets empty standard input (add --stdin to pass it on)`)
    elseif first ~= nil then
        error(`there is standard input for {command[1]}: add --stdin to pass it on`, 0)
    end
end
local result = process.run(ctx, command, {env = variables, input = input, stdout = "inherit", stderr = "inherit"})
assert(result.success, `{command[1]} failed with status {result.status}`)
