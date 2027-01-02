--!strict
-- fino: script
-- Create a project from a template directory, with `{{name}}` filled in.
-- The name is the last part of DESTINATION. It replaces `{{name}}` in file contents, file
-- names and directory names. `.git` is not copied. The template is checked before the first write.
-- Exits with 1 when the template cannot be used or DESTINATION exists, and 2 for wrong usage.
-- Usage: fino new-project.luau TEMPLATE DESTINATION
-- Replaces: `cp -r template app && grep -rl '{{name}}' app | xargs sed -i 's/{{name}}/app/g'` (shell) or Cookiecutter (Python)
local fs = require("@fino/fs")
local fs_walk = require("@fino/fs-walk")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then
    process.exit(ctx, 2, "usage: new-project.luau TEMPLATE DESTINATION")
end
local template, destination = argv[1], argv[2]
local name = path.basename(ctx, destination) or ""
-- The name ends up in file names and package files, so keep it plain.
if string.match(name, "^%w[%w_-]*$") == nil then
    process.exit(ctx, 2, `the project name must be letters, digits, - and _, not "{if name == "" then destination else name}"`)
end
local function fill(text: string): string
    return (string.gsub(text, "{{name}}", name))
end

local there, info = pcall(fs.metadata, ctx, template .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {template}`) end
-- Listed and checked before the first write, also because DESTINATION can be inside the template.
local plan: {{entry: fs_walk.Entry, target: string, text: string?}} = {}
local sources: {[string]: string} = {}
for entry in fs.walk(ctx, template) do
    local relative = string.sub(entry.path, #path.join(ctx, template, "") + 1)
    if string.find(`/{relative}/`, "[/\\]%.git[/\\]") then continue end
    local target = path.join(ctx, destination, fill(relative))
    local text = if entry.kind == "file" then fs.read(ctx, entry.path) else ""
    if entry.kind ~= "file" and entry.kind ~= "directory" then
        process.exit(ctx, 1, `{entry.path} is a {entry.kind}, and a template can hold only files and directories`)
    elseif sources[target] ~= nil then
        process.exit(ctx, 1, `{sources[target]} and {entry.path} would both become {target}`)
    elseif fill(text) ~= text and assert(fs.metadata(ctx, entry.path)).readonly then
        process.exit(ctx, 1, `{entry.path} is read-only, so the name cannot be filled in`)
    end
    sources[target] = entry.path
    table.insert(plan, {entry = entry, target = target, text = if fill(text) ~= text then fill(text) else nil})
end
if fs.metadata(ctx, destination) ~= nil then process.exit(ctx, 1, `{destination} exists already`) end
fs.mkdir(ctx, destination)
local files = 0
for _, step in plan do
    if step.entry.kind == "directory" then
        fs.mkdir(ctx, step.target)
    else
        -- Copy first, because fs.write to a new file would lose the executable bit.
        fs.copy_file(ctx, step.entry.path, step.target)
        if step.text ~= nil then
            fs.write(ctx, step.target, step.text)
        end
        files += 1
    end
end
io.write_line(ctx, `created {destination} with {files} files`)
