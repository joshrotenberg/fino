--!strict
-- fino: script
-- Rebuild the table of contents between two markers in a Markdown file.
-- The markers are the lines <!-- toc --> and <!-- /toc -->.
-- Usage: fino markdown-toc.luau FILE
-- Replaces: `npx markdown-toc -i README.md` (Node.js)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local file = argv[1] or error("usage: markdown-toc.luau FILE")
local before: {string}, after: {string} = {}, {}
local links: {string} = {}
local used: {[string]: number} = {}
local fenced = false
local place = "before"

for _, line in fs.read_lines(ctx, file) do
    if place == "inside" and line ~= "<!-- /toc -->" then
        continue
    end
    if line == "<!-- toc -->" and not fenced then
        place = "inside"
        table.insert(before, line)
        continue
    elseif place == "inside" then
        place = "after"
    end
    table.insert(if place == "before" then before else after, line)

    if string.sub(line, 1, 3) == "```" then
        fenced = not fenced
    end
    local marks, title = string.match(line, "^(##+) +(.-) *#*$")
    if not fenced and marks ~= nil and title ~= nil then
        -- GitHub drops punctuation, joins words with dashes and numbers repeats.
        local slug = string.gsub(string.gsub(string.lower(title), "[^%w%s_\128-\255-]", ""), "%s", "-")
        local count = used[slug] or 0
        used[slug] = count + 1
        local anchor = if count > 0 then `{slug}-{count}` else slug
        table.insert(links, `{string.rep("  ", #marks - 2)}- [{title}](#{anchor})`)
    end
end
if place ~= "after" then
    error(`{file} needs the lines <!-- toc --> and <!-- /toc -->`)
end

fs.write(ctx, file, `{table.concat(before, "\n")}\n{table.concat(links, "\n")}\n{table.concat(after, "\n")}\n`)
io.write_line(ctx, `{file}: {#links} headings`)
