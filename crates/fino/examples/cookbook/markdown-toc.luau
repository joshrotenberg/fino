--!strict
-- fino: script
-- Rebuild the table of contents between two markers in a Markdown file.
-- The markers are the lines <!-- toc --> and <!-- /toc --> or <!-- tocstop -->. Headings start with #.
-- Anchors follow GitHub, but Fino lowercases only A to Z, so the anchor of "Über" differs.
-- Exits with 1 when FILE cannot be read or lacks the two lines, and 2 for wrong usage.
-- Usage: fino markdown-toc.luau FILE
-- Replaces: `npx markdown-toc -i README.md` (Node.js)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local regex = require("@fino/regex")
local ctx, argv = host.arguments(...)
local file = argv[1] or process.exit(ctx, 2, "usage: markdown-toc.luau FILE")
local out: {string}, links: {string}, used: {[string]: number} = {}, {}, {}
local fence: string?, place, first, ending = nil, "before", 0, ""
local function anchor(title: string): string
    local slug = string.gsub(regex.replace_all("[^\\w -]", string.lower(title), ""), " ", "-")
    local unique = slug
    while used[unique] ~= nil do
        used[slug] += 1
        unique = `{slug}-{used[slug]}`
    end
    used[unique] = 0
    return unique
end
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
for number, raw in string.split(text, "\n") do
    local line = string.gsub(raw, "\r$", "")
    if place == "inside" and line ~= "<!-- /toc -->" and line ~= "<!-- tocstop -->" then
        local item = string.match(line, "^%s*$") or string.match(line, "^%s*[-*+] ") or string.match(line, "^%s*%d+[.)] ")
        if not item then
            process.exit(ctx, 1, `{file} needs the lines <!-- toc --> and <!-- /toc --> with only a list between them, not: {line}`)
        end
        continue
    end
    place = if place == "inside" then "after" else place
    table.insert(out, raw)
    if line == "<!-- toc -->" and place == "before" and fence == nil then
        place, first, ending = "inside", #out + 1, string.sub(raw, #line + 1)
    end
    -- A fence ends with the same characters, at least as many, and nothing after them.
    local mark, info = string.match(line, "^ ? ? ?([`~][`~][`~]+)%s*(.*)$")
    if mark ~= nil and fence ~= nil and string.sub(mark, 1, #fence) == fence and info == "" then
        fence = nil
    elseif mark ~= nil and fence == nil and not string.find(info or "", "`", 1, true) then
        fence = mark
    end
    local marks, heading = string.match(line, "^(#+)%s+(.-)%s*$")
    if fence == nil and marks ~= nil and heading ~= nil then
        if utf8.len(heading) == nil then
            process.exit(ctx, 1, `{file}:{number}: the heading is not UTF-8`)
        end
        -- Drop closing marks and images, and keep only the text of links.
        local title = string.gsub(string.gsub(heading, "%s+#+$", ""), "!%[[^%]]*%]%([^)]*%)%s*", "")
        title = string.gsub(title, "%[([^%]]*)%]%([^)]*%)", "%1")
        local target = anchor(string.gsub(title, "%f[%w_]_([^_]+)_%f[^%w_]", "%1"))
        if #marks > 1 then
            table.insert(links, `{string.rep("  ", #marks - 2)}- [{title}](#{target}){ending}`)
        end
    end
end
if place ~= "after" then process.exit(ctx, 1, `{file} needs the lines <!-- toc --> and <!-- /toc -->`) end
table.move(out, first, #out, first + #links)
fs.write(ctx, file, table.concat(table.move(links, 1, #links, first, out), "\n"))
io.write_line(ctx, `{file}: {#links} headings`)
