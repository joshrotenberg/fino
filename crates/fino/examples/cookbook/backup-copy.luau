--!strict
-- fino: script
-- Copy a directory to a dated backup and keep only the newest backups.
-- Older backups are listed, and deleted only with --prune. BACKUPS must exist, so that
-- a backup disk that is not mounted gives an error. DATE is today unless it is given.
-- A run that is killed can leave a `.fino-copy-dir-*` directory in BACKUPS: delete it by hand.
-- Exits with 1 when a directory cannot be listed, today's backup exists or a later one does,
-- and 2 for wrong usage.
-- Usage: fino backup-copy.luau [--prune] SOURCE BACKUPS KEEP [DATE]
-- Replaces: `cp -a notes "backups/notes-$(date +%F)"; ls -d backups/notes-* | sort -r | tail -n +8 | xargs rm -rf` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "backup-copy",
    arguments = {
        source = cli.string({help = "The directory to copy"}),
        backups = cli.string({help = "Where the copies are"}),
        keep = cli.integer({help = "How many copies to keep"}),
        date = cli.string({optional = true, help = "Date in the name of the copy, today if left out"}),
    },
    options = {prune = cli.flag({help = "Delete the older copies"})},
})
local prune, backups, keep = args.prune, args.backups, args.keep
-- Normalized, because fs.copy_dir refuses the slash that a shell completes.
local source = path.normalize(ctx, args.source)
if keep < 1 then
    process.exit(ctx, 2, `KEEP must be a whole number from 1, not {keep}`)
end
-- A date that is not in the calendar, such as 2026-13-99, would sort as the newest one.
local function isDate(text: string): boolean
    local year, month, day = string.match(text, "^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
    local noon = {year = tonumber(year) or 0, month = tonumber(month) or 0, day = tonumber(day) or 0, hour = 12}
    return noon.year >= 1970 and os.date("%Y-%m-%d", os.time(noon :: any)) == text
end
local date = args.date or os.date("%Y-%m-%d")
if not isDate(date) then
    process.exit(ctx, 2, `DATE must be a day such as 2026-01-31, not "{date}"`)
end
local name = path.basename(ctx, source) or process.exit(ctx, 2, `"{args.source}" has no name to use for the backup`)
local there, info = pcall(fs.metadata, ctx, source .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {source}`) end
-- Only names this script writes count as backups. The dates sort as text.
local found: {string} = {}
local listed, entries = pcall(fs.list, ctx, backups)
if not listed then process.exit(ctx, 1, `cannot list {backups}`) end
for _, entry in entries do
    local rest = string.sub(entry.name, #name + 2)
    if entry.name == `{name}-{rest}` and entry.kind == "directory" and isDate(rest) then
        if rest > date then
            process.exit(ctx, 1, `{entry.name} is later than the new backup of {date}, so nothing was copied or deleted`)
        end
        table.insert(found, path.join(ctx, backups, entry.name))
    end
end

local target = path.join(ctx, backups, `{name}-{date}`)
if fs.metadata(ctx, target) ~= nil then process.exit(ctx, 1, `{target} exists already`) end
local copied, problem = pcall(function() fs.copy_dir(ctx, source, target) end)
if not copied then process.exit(ctx, 1, `{string.match(tostring(problem), "[^\n]+")}`) end
io.write_line(ctx, `copied {source} to {target}`)
-- The new backup is one of those to keep, and it is not in `found`.
for index = 1, #found + 1 - keep do
    if prune then
        fs.rmdir(ctx, found[index], {recursive = true})
    end
    io.write_line(ctx, if prune then `deleted {found[index]}` else `old: {found[index]} (add --prune)`)
end
