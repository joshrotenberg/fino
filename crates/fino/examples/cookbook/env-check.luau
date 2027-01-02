--!strict
-- fino: script
-- Compare a .env file with its example and name the missing and extra keys.
-- Exits with 1 when a key is missing, and 2 for a file that cannot be read or a line that is not KEY=VALUE.
-- Usage: fino env-check.luau [ENV_FILE] [EXAMPLE_FILE]
-- Replaces: `diff <(cut -d= -f1 .env | sort) <(cut -d= -f1 .env.example | sort)` (Bash)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local actualFile, exampleFile = argv[1] or ".env", argv[2] or ".env.example"

local function keys(file: string): {string}
    local found: {string} = {}
    local read, lines = pcall(fs.read_lines, ctx, file)
    if not read then process.exit(ctx, 2, `cannot read {file}`) end
    for number, line in lines do
        -- Some Windows editors put a byte order mark before the first line.
        local text = string.gsub(string.gsub(line, "^\239\187\191", ""), "^%s*export%s+", "")
        if string.match(text, "^%s*$") == nil and string.match(text, "^%s*#") == nil then
            local key = string.match(text, "^%s*([%w_]+)%s*=")
            table.insert(found, key or process.exit(ctx, 2, `{file}:{number}: expected KEY=VALUE`))
        end
    end
    return found
end

local actual, example = keys(actualFile), keys(exampleFile)
local missing: {string} = {}
for _, key in example do
    if table.find(actual, key) == nil then
        table.insert(missing, key)
    end
end
for _, key in actual do
    if table.find(example, key) == nil then
        io.write_line(ctx, `extra: {key} is not in {exampleFile}`)
    end
end
if #missing > 0 then
    process.exit(ctx, 1, `{actualFile} is missing {table.concat(missing, ", ")}`)
end
io.write_line(ctx, `{actualFile} has all {#example} keys`)
