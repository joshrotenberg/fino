--!strict
-- fino: script
-- The mdBook preprocessor of the documentation site. `site/book.toml` runs it.
-- 1. A link to a file outside the book points at GitHub.
-- 2. `{{#include FILE.md}}` inlines a page from elsewhere in the repository,
--    and its relative links keep working.
-- 3. The generated pages in docs/reference become the last part of the book.
--    Without that directory nothing is added.
-- 4. The samples that `playground.luau samples` found to work in the browser
--    get the data for their Run button. Without its list there are no buttons.
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local paths = require("@fino/path")
local samples = require("./doc-samples")
local ctx, argv = host.arguments(...)

type Chapter = {
    name: string,
    content: string,
    number: unknown,
    sub_items: {unknown},
    path: unknown,
    source_path: unknown,
    parent_names: {string},
}

local FILES = "https://github.com/joshrotenberg/fino/blob/main/"

-- mdBook first asks whether the renderer is supported. Exit status 0 means yes.
if argv[1] == "supports" then
    return
end

local function read_input(): string
    local parts: {string} = {}
    while true do
        local part = io.read(ctx, 16384)
        if part == nil then
            return table.concat(parts)
        end
        table.insert(parts, part)
    end
end

--- Resolves `.` and `..` in a path with `/` separators.
local function normalize(path: string): string
    local parts: {string} = {}
    for part in string.gmatch(path, "[^/]+") do
        if part == ".." and #parts > 0 and parts[#parts] ~= ".." then
            table.remove(parts)
        elseif part ~= "." then
            table.insert(parts, part)
        end
    end
    return table.concat(parts, "/")
end

local function dirname(path: string): string
    return string.match(path, "^(.*)/[^/]*$") or ""
end

--- The path that leads from the directory `from` to `target`.
local function relative(from: string, target: string): string
    local start = string.split(from, "/")
    local finish = string.split(target, "/")
    local same = 0
    while same < #start and same < #finish - 1 and start[same + 1] == finish[same + 1] do
        same += 1
    end
    return string.rep("../", #start - same) .. table.concat(finish, "/", same + 1)
end

local input = json.decode(read_input()) :: any
local context, book = input[1], input[2]
local source = paths.normalize(ctx, paths.join(ctx, context.root, context.config.book.src))
local repository = paths.dirname(ctx, source)
local docs = assert(paths.basename(ctx, source), "the book source has no name")

local pages: {[string]: boolean} = {}

--- Rewrites the links of one line. `base` is the directory that the links
--- start from and `out` the directory of the page that shows them.
local function rewrite_line(line: string, base: string, out: string): string
    -- Every second piece is inline code.
    local pieces = string.split(line, "`")
    for index = 1, #pieces, 2 do
        pieces[index] = string.gsub(pieces[index], "%]%(([^)%s]+)%)", function(target): string
            if string.find(target, "^%a[%w+.-]*:") or string.sub(target, 1, 1) == "#" then
                return `]({target})`
            end
            local path, fragment = string.match(target, "^([^#]*)(.*)$")
            local file = normalize(`{base}/{path}`)
            local in_docs = string.sub(file, 1, #docs + 1) == docs .. "/"
            if pages[file] or (in_docs and string.sub(file, -3) ~= ".md") then
                file = string.gsub(file, "/README%.md$", "/index.md")
                return `]({relative(out, file)}{fragment})`
            end
            return `]({FILES}{file}{fragment})`
        end)
    end
    return table.concat(pieces, "`")
end

local function rewrite(text: string, base: string, out: string): string
    local lines = string.split(text, "\n")
    local fence: string? = nil
    for index, line in lines do
        local ticks = string.match(line, "^%s*(```+)")
        if fence ~= nil then
            if ticks and #ticks >= #fence and string.match(line, "^%s*`+%s*$") then
                fence = nil
            end
        elseif ticks then
            fence = ticks
        else
            local include = string.match(line, "^{{#include ([^:}]+%.md)}}$")
            if include then
                local file = normalize(`{base}/{include}`)
                local included = fs.read(ctx, paths.join(ctx, repository, file))
                lines[index] = rewrite((string.gsub(included, "\n$", "")), dirname(file), out)
            else
                lines[index] = rewrite_line(line, base, out)
            end
        end
    end
    return table.concat(lines, "\n")
end

local function each_chapter(items: {any}, visit: (Chapter) -> ())
    for _, item in items do
        if type(item) == "table" and item.Chapter then
            visit(item.Chapter)
            each_chapter(item.Chapter.sub_items, visit)
        end
    end
end

local function page(name: string, file: string, parents: {string}): Chapter
    local text = fs.read(ctx, paths.join(ctx, source, file))
    return {
        name = name,
        content = text,
        number = json.null,
        sub_items = json.array(),
        path = string.gsub(file, "README%.md$", "index.md"),
        source_path = file,
        parent_names = json.array(parents),
    }
end

type Sample = {
    page: string, line: number, body: string, before: string, after: string,
    path: string, args: {string}, files: {[string]: string},
}

local list = paths.join(ctx, repository, "target/playground/site.json")
local playground: {directory: string, samples: {Sample}}? = nil
if fs.metadata(ctx, list) ~= nil then
    playground = json.decode(fs.read(ctx, list)) :: any
end

--- The data that site/playground.js reads.
local function data(value: unknown): string
    local text = string.gsub(json.encode(value), "<", "\\u003c")
    return `<script type="application/json" class="fino-playground">{text}</script>`
end

--- Marks the samples of a page that run in the playground. The data goes in
--- with `fill` after the links are rewritten, because it can look like one.
local function mark(file: string, text: string): (string, (string) -> string)
    local values: {string} = {}
    if playground == nil then
        return text, function(marked) return marked end
    end
    local function marker(value: string): string
        table.insert(values, value)
        return `<!-- playground {#values} -->`
    end
    local lines = string.split(text, "\n")
    if file == "playground.md" then
        table.insert(lines, "\n" .. marker(data({directory = playground.directory})))
    else
        for _, block in samples.blocks(text) do
            for _, sample in playground.samples do
                -- The page can have changed since the samples ran.
                if sample.page == file and sample.line == block.first and sample.body == block.body then
                    local indent = string.match(lines[block.first], "^%s*") or ""
                    lines[block.last] ..= "\n" .. indent .. marker(data({
                        directory = playground.directory,
                        path = sample.path,
                        args = json.array(sample.args),
                        files = sample.files,
                        before = sample.before,
                        after = sample.after,
                    }))
                end
            end
        end
    end
    return table.concat(lines, "\n"), function(marked)
        return (string.gsub(marked, "<!%-%- playground (%d+) %-%->", function(index): string
            return values[assert(tonumber(index))]
        end))
    end
end

-- mdBook 0.5 calls the list `items`. Version 0.4 called it `sections`.
local items: {any} = book.items or book.sections

local reference = fs.metadata(ctx, paths.join(ctx, source, "reference/README.md"))
if reference ~= nil then
    local title = "Module reference"
    local index = page(title, "reference/README.md", {})
    for _, entry in fs.list(ctx, paths.join(ctx, source, "reference")) do
        local name = string.match(entry.name, "^(.+)%.md$")
        if name and name ~= "README" then
            table.insert(index.sub_items, {Chapter = page(name, `reference/{entry.name}`, {title})})
        end
    end
    table.insert(items, {PartTitle = title})
    table.insert(items, {Chapter = index})
end

each_chapter(items, function(chapter)
    if type(chapter.source_path) == "string" then
        pages[`{docs}/{chapter.source_path}`] = true
    end
end)
each_chapter(items, function(chapter)
    if type(chapter.source_path) == "string" then
        local base = dirname(`{docs}/{chapter.source_path}`)
        local marked, fill = mark(chapter.source_path, chapter.content)
        chapter.content = fill(rewrite(marked, base, base))
    end
end)
io.write(ctx, json.encode(book))
