--!strict
-- fino: script
-- Create a project from a template directory, with `{{name}}` filled in.
-- The name is the last part of DESTINATION. It replaces `{{name}}` in file contents, file
-- names and directory names. The template's own `.git` is not copied.
-- Usage: fino new-project.luau TEMPLATE DESTINATION
-- Replaces: `cp -r template app && grep -rl '{{name}}' app | xargs sed -i 's/{{name}}/app/g'` (shell) or Cookiecutter (Python)
local fs = require("@fino/fs")
local fs_walk = require("@fino/fs-walk")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    error("usage: new-project.luau TEMPLATE DESTINATION", 0)
end
local template, destination = argv[1], argv[2]
local name = path.basename(ctx, destination)
-- The name ends up in file names and package files, so keep it plain.
if name == nil or string.match(name, "^%w[%w_-]*$") == nil then
    error(`the project name must be letters, digits, - and _, not "{name or destination}"`, 0)
end
local function fill(text: string): string
    return (string.gsub(text, "{{name}}", name))
end

-- List the template before the first write, in case DESTINATION is inside it.
local entries: {fs_walk.Entry} = {}
for entry in fs.walk(ctx, template) do
    table.insert(entries, entry)
end

fs.mkdir(ctx, destination)
local skip = #path.join(ctx, template, "")
local files = 0
for _, entry in entries do
    local relative = string.sub(entry.path, skip + 1)
    local target = path.join(ctx, destination, fill(relative))
    if string.match(relative, "^[^/\\]+") == ".git" then
        continue
    elseif entry.kind == "directory" then
        fs.mkdir(ctx, target)
    elseif entry.kind == "file" then
        -- Copy first, because fs.write to a new file would lose the executable bit.
        fs.copy_file(ctx, entry.path, target)
        local text = fs.read(ctx, target)
        if fill(text) ~= text then
            fs.write(ctx, target, fill(text))
        end
        files += 1
    else
        error(`{entry.path} is a {entry.kind}, and a template can hold only files and directories`, 0)
    end
end
io.write_line(ctx, `created {destination} with {files} files`)
