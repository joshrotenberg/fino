--!strict
-- fino: script
-- List the date, file and title of Markdown posts from their front matter, newest first.
-- A file without front matter, such as a README, is named on stderr and left out.
-- Exits with 1 when there are no posts or one cannot be read as a post, and 2 for wrong usage.
-- Usage: fino front-matter.luau DIRECTORY
-- Replaces: `grep -m1 -H '^date:' posts/*.md | sort -t: -k3 -r`, and again for the titles (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local yaml = require("@fino/yaml")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: front-matter.luau DIRECTORY") end
local directory = argv[1]
type Post = {date: string, path: string, title: string}

local posts: {Post} = {}
local there, info = pcall(fs.metadata, ctx, directory .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {directory}`) end
local listed, files = pcall(fs.glob, ctx, directory, "**/*.md")
if not listed then process.exit(ctx, 1, `{string.match(tostring(files), "[^\n]+")}`) end
for _, path in files do
    local lines = fs.read_lines(ctx, path)
    local last = 2
    while lines[last] ~= nil and not string.match(lines[last], "^%-%-%-%s*$") do
        last += 1
    end
    -- The file can start with a byte order mark.
    if not string.match(lines[1] or "", "^[\xEF\xBB\xBF]*%-%-%-%s*$") or lines[last] == nil then
        io.write_error_line(ctx, `skipped {path}: no front matter between two --- lines`)
        continue
    end
    local ok, fields = pcall(yaml.decode, table.concat(lines, "\n", 2, last - 1))
    if not ok then
        local line, problem = string.match(tostring(fields), "line (%d+), column %d+: ([^\n]+)")
        -- The YAML starts on the second line of the file.
        process.exit(ctx, 1, `{path}:{(tonumber(line) or 0) + 1}: {problem or fields}`)
    end
    local post: {[string]: unknown} = if type(fields) == "table" then fields :: any else {}
    local title, date = post.title, post.date
    -- An unquoted title such as 1984 is a number in YAML.
    if type(title) ~= "string" and type(title) ~= "number" then
        process.exit(ctx, 1, `{path}: the front matter needs a title`)
    elseif type(date) ~= "string" or not string.match(date, "^%d%d%d%d%-%d%d%-%d%d") then
        process.exit(ctx, 1, `{path}: the front matter needs a date such as 2026-01-02`)
    end
    table.insert(posts, {date = string.sub(date :: string, 1, 10), path = path, title = tostring(title)})
end
if #posts == 0 then
    process.exit(ctx, 1, `{directory}: no .md files with front matter`)
end

table.sort(posts, function(a: Post, b: Post)
    return if a.date == b.date then a.path < b.path else a.date > b.date
end)
for _, post in posts do
    io.write_line(ctx, `{post.date}  {post.path}  {post.title}`)
end
