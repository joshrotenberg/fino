--!strict
-- fino: script
-- Link the dotfiles of a directory into a home directory, and leave everything that exists alone.
-- Every name that starts with a dot is linked, except `.git`, `.gitignore`, `.gitmodules` and `.DS_Store`.
-- DOTFILES must be an absolute path, because the links store it. HOME is `$HOME` unless given.
-- Exits with 1 when a name was not linked, and 2 for wrong usage, a DOTFILES that cannot be listed or a HOME that is
-- missing or is a file.
-- Usage: fino link-dotfiles.luau DOTFILES [HOME]
-- Replaces: `for f in ~/dotfiles/.[!.]*; do ln -s "$f" ~/; done` (shell) or GNU Stow
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local dotfiles = argv[1]
if dotfiles == nil or #argv > 2 then
    process.exit(ctx, 2, "usage: link-dotfiles.luau DOTFILES [HOME]")
end
if string.sub(dotfiles, 1, 1) ~= "/" then
    process.exit(ctx, 2, `DOTFILES must be an absolute path, not "{dotfiles}"`)
end
local home = argv[2] or env.get(ctx, "HOME") or ""
if home == "" then
    process.exit(ctx, 2, "HOME is not set, so give the home directory as the second argument")
end

local ignored = {[".git"] = true, [".gitignore"] = true, [".gitmodules"] = true, [".DS_Store"] = true}
local kept = 0
local there, info = pcall(fs.metadata, ctx, home .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {home}`) end
local listed, entries = pcall(fs.list, ctx, dotfiles)
if not listed then process.exit(ctx, 2, `cannot list {dotfiles}`) end
for _, entry in entries do
    if string.sub(entry.name, 1, 1) == "." and not ignored[entry.name] then
        local target = path.normalize(ctx, path.join(ctx, dotfiles, entry.name))
        local link = path.join(ctx, home, entry.name)
        local existing = fs.metadata(ctx, link)
        if existing == nil then
            fs.symlink(ctx, target, link)
            io.write_line(ctx, `linked {entry.name}`)
        elseif existing.kind ~= "symlink" then
            kept += 1
            io.write_line(ctx, `kept {entry.name}: a {existing.kind} is there`)
        elseif fs.read_link(ctx, link) ~= target then
            kept += 1
            io.write_line(ctx, `kept {entry.name}: it links to {fs.read_link(ctx, link)}`)
        end
    end
end
if kept > 0 then
    process.exit(ctx, 1, `{kept} not linked: move them away and run this again`)
end
