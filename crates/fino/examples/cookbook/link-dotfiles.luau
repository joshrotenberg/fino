--!strict
-- fino: script
-- Link the dotfiles of a directory into a home directory, and leave everything that exists alone.
-- Every name that starts with a dot is linked, except `.git`, `.gitignore`, `.gitmodules` and `.DS_Store`.
-- DOTFILES must be an absolute path, because the links store it. HOME is `$HOME` unless given.
-- Usage: fino link-dotfiles.luau DOTFILES [HOME]
-- Replaces: `for f in ~/dotfiles/.[!.]*; do ln -s "$f" ~/; done` (shell) or GNU Stow
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local dotfiles = argv[1]
if dotfiles == nil or #argv > 2 then
    error("usage: link-dotfiles.luau DOTFILES [HOME]", 0)
end
if string.sub(dotfiles, 1, 1) ~= "/" then
    error(`DOTFILES must be an absolute path, not "{dotfiles}"`, 0)
end
local home = argv[2] or env.get(ctx, "HOME")
if home == nil or home == "" then
    error("HOME is not set, so give the home directory as the second argument", 0)
end

local ignored = {[".git"] = true, [".gitignore"] = true, [".gitmodules"] = true, [".DS_Store"] = true}
local kept = 0
for _, entry in fs.list(ctx, dotfiles) do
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
    error(`{kept} not linked: move them away and run this again`, 0)
end
