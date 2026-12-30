--!strict
-- fino: script
-- Copy a directory to a dated backup and keep only the newest backups.
-- Older backups are listed, and deleted only with --prune. BACKUPS must exist, so that
-- a backup disk that is not mounted gives an error. DATE is today unless it is given.
-- Usage: fino backup-copy.luau [--prune] SOURCE BACKUPS KEEP [DATE]
-- Replaces: `cp -a notes "backups/notes-$(date +%F)"; ls -d backups/notes-* | sort -r | tail -n +8 | xargs rm -rf` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local prune = argv[1] == "--prune"
if prune then
    table.remove(argv, 1)
end
if #argv < 3 or #argv > 4 then
    error("usage: backup-copy.luau [--prune] SOURCE BACKUPS KEEP [DATE]", 0)
end
-- Normalized, because fs.copy_dir refuses the slash that a shell completes.
local source, backups = path.normalize(ctx, argv[1]), argv[2]
local keep = tonumber(argv[3])
if keep == nil or keep < 1 or keep % 1 ~= 0 then
    error(`KEEP must be a whole number from 1, not "{argv[3]}"`, 0)
end
local datePattern = "^%d%d%d%d%-%d%d%-%d%d$"
local date = argv[4] or os.date("%Y-%m-%d")
if string.match(date, datePattern) == nil then
    error(`DATE must look like 2026-01-31, not "{date}"`, 0)
end
local name = path.basename(ctx, source)
if name == nil then
    error(`"{argv[1]}" has no name to use for the backup`, 0)
end

local prefix = name .. "-"
local target = path.join(ctx, backups, prefix .. date)
fs.copy_dir(ctx, source, target)
io.write_line(ctx, `copied {source} to {target}`)

-- Only names this script writes count as backups. The dates sort as text.
local found: {string} = {}
for _, entry in fs.list(ctx, backups) do
    local rest = string.sub(entry.name, #prefix + 1)
    local ours = string.sub(entry.name, 1, #prefix) == prefix and string.match(rest, datePattern) ~= nil
    if ours and entry.kind == "directory" then
        table.insert(found, path.join(ctx, backups, entry.name))
    end
end
for index = 1, #found - keep do
    if prune then
        fs.rmdir(ctx, found[index], {recursive = true})
    end
    io.write_line(ctx, if prune then `deleted {found[index]}` else `old: {found[index]} (add --prune)`)
end
