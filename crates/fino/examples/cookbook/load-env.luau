--!strict
-- fino: script
-- Run a command with the variables of a .env file.
-- Values can stand in single or double quotes. $NAME and \n in a value are kept as they are.
-- Usage: fino load-env.luau ENV_FILE COMMAND [ARG ...]
-- Replaces: `set -a; . ./.env; set +a; npm start` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

assert(#argv >= 2, "usage: load-env.luau ENV_FILE COMMAND [ARG ...]")
local file = argv[1]
local command = table.move(argv, 2, #argv, 1, {})

local variables: {[string]: string | false} = {}
for number, line in fs.read_lines(ctx, file) do
    local text = string.gsub(line, "^%s*export%s+", "")
    if string.match(text, "^%s*$") or string.match(text, "^%s*#") then
        continue
    end
    local name, value = string.match(text, "^%s*([%a_][%w_]*)%s*=%s*(.-)%s*$")
    if name == nil or value == nil then
        error(`{file}:{number}: expected NAME=VALUE`, 0)
    end
    local quote = string.match(value, "^[\"']")
    if quote then
        -- Only a comment may follow the closing quote.
        local inner, after = string.match(value, `^{quote}([^{quote}]*){quote}%s*(.*)$`)
        if inner == nil or (after ~= "" and string.sub(after or "", 1, 1) ~= "#") then
            error(`{file}:{number}: {name} has no closing quote at the end`, 0)
        end
        variables[name] = inner
    else
        -- A # starts a comment only after a space, so that URL#part keeps its end.
        variables[name] = string.gsub(string.gsub(value, "^#.*$", ""), "%s+#.*$", "")
    end
end

local result = process.run(ctx, command, {env = variables, stdout = "inherit", stderr = "inherit"})
if not result.success then
    error(`{command[1]} failed with status {result.status}`, 0)
end
