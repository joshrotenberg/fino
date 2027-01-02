--!strict
-- fino: script
-- Check a commit message against Conventional Commits and list every problem.
-- As a hook, .git/hooks/commit-msg runs: fino PATH/commit-message-check.luau "$1"
-- Exits with 1 when the message needs a change, and 2 for wrong usage or a file that cannot be read.
-- Usage: fino commit-message-check.luau MESSAGE_FILE
-- Replaces: `head -1 "$1" | grep -qE '^(feat|fix|docs)(\(.+\))?!?: .{1,60}$'` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local file = argv[1] or process.exit(ctx, 2, "usage: commit-message-check.luau MESSAGE_FILE")
local types = {"build", "chore", "ci", "docs", "feat", "fix", "perf", "refactor", "revert", "style", "test"}

-- Git removes # comment lines and blank lines at the start after this hook, so skip them here.
local lines: {string} = {}
local read, all = pcall(fs.read_lines, ctx, file)
if not read then process.exit(ctx, 2, `cannot read {file}`) end
for _, line in all do
    -- With `git commit -v` the diff follows this line. It is not a part of the message.
    if string.match(line, "^# %-+ >8 %-+$") then
        break
    end
    if string.sub(line, 1, 1) ~= "#" and (#lines > 0 or string.match(line, "%S")) then
        table.insert(lines, line)
    end
end
local subject = lines[1] or process.exit(ctx, 1, "the commit message is empty")

-- Git writes these subjects itself.
for _, prefix in {"Merge ", "Revert \"", "fixup! ", "squash! ", "amend! "} do
    if string.sub(subject, 1, #prefix) == prefix then
        return
    end
end

local problems: {string} = {}
local kind, middle, text = string.match(subject, "^(%a+)([^:]*): (.*)$")
if kind == nil or not (string.match(middle or "", "^!?$") or string.match(middle or "", "^%([^()%s]+%)!?$")) then
    table.insert(problems, "write the subject as type(scope): text or type: text")
else
    if table.find(types, kind) == nil then
        table.insert(problems, `"{kind}" is not one of {table.concat(types, ", ")}`)
    end
    if not string.match(text or "", "^%S") then
        table.insert(problems, "put one space and a text after the colon")
    end
end
local length = utf8.len(subject) or #subject
if length > 72 then
    table.insert(problems, `the subject has {length} characters, and the limit is 72`)
end
if string.match(subject, "%.$") then
    table.insert(problems, "remove the period at the end of the subject")
end
if string.match(lines[2] or "", "%S") then
    table.insert(problems, "leave the second line blank")
end
if #problems > 0 then
    io.write_error_line(ctx, `{subject}\n  - {table.concat(problems, "\n  - ")}`)
    process.exit(ctx, 1, "the commit message needs a change")
end
