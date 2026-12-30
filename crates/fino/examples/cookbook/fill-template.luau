--!strict
-- fino: script
-- Fill ${NAME} in a text file from the environment, and fail when a name is not set.
-- $NAME without braces stays as it is. A variable that is set to nothing counts as set.
-- Usage: fino fill-template.luau TEMPLATE > OUTPUT
-- Replaces: `envsubst < deploy.yaml.tmpl > deploy.yaml`, which fills a missing name with nothing (shell)
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then error("usage: fill-template.luau TEMPLATE > OUTPUT", 0) end
local file = argv[1]
local problems: {string} = {}
-- Split at \n only, so \r\n line endings and the end of the file stay as written.
local lines = string.split(fs.read(ctx, file), "\n")
for number, line in lines do
    lines[number] = string.gsub(line, "%${([%a_][%w_]*)}", function(name: string): string
        local value = env.get(ctx, name)
        local problem = `{file}:{number}: {name} is not set`
        if value == nil and not table.find(problems, problem) then
            table.insert(problems, problem)
        end
        return value or ""
    end)
end
-- Report every missing name at once, and write nothing in that case.
if #problems > 0 then
    error(table.concat(problems, "\n"), 0)
end
io.write(ctx, table.concat(lines, "\n"))
