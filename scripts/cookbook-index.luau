--!strict
-- fino: script
-- Rebuild the index in the cookbook README from the script headers.
-- Usage: fino scripts/cookbook-index.luau [--check] [DIRECTORY]
-- With --check, change nothing and fail when the README is out of date.
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

local JOBS = {
    "Files and directories",
    "Text and data formats",
    "Processes and pipelines",
    "Git",
    "System",
    "HTTP and networking",
    "Concurrency and time",
    "SQLite",
    "Reports and encoding",
    "Testing, MCP and small tools",
}
local START, END = "<!-- index:start -->\n", "<!-- index:end -->\n"

local args = cli.parse(ctx, argv, {
    name = "cookbook-index",
    arguments = {directory = cli.string({default = "crates/fino/examples/cookbook", help = "Where the scripts are"})},
    options = {check = cli.flag({help = "Change nothing, and fail when the README is out of date"})},
})
local check, directory = args.check, args.directory

local function header(name: string): {purpose: string, usage: string, replaces: string}
    local purpose: string?, usage: string?, replaces: string? = nil, nil, nil
    for _, line in fs.read_lines(ctx, `{directory}/{name}.luau`) do
        local comment = string.match(line, "^%-%- (.+)$")
        if comment ~= nil and string.sub(comment, 1, 6) ~= "fino: " then
            usage = usage or string.match(comment, "^Usage: (.+)$")
            replaces = replaces or string.match(comment, "^Replaces: (.+)$")
            purpose = purpose or comment
        elseif comment == nil and string.sub(line, 1, 3) ~= "--!" then
            break
        end
    end
    if purpose == nil or purpose == `Usage: {usage}` or purpose == `Replaces: {replaces}` then
        error(`{name}.luau: the header comment must start with one line that says what the script does`)
    end
    return {
        purpose = purpose,
        usage = usage or error(`{name}.luau: the header comment has no "-- Usage: ..." line`),
        replaces = replaces or error(`{name}.luau: the header comment has no "-- Replaces: ..." line`),
    }
end

local rows: {[string]: {string}} = {}
for _, job in JOBS do
    rows[job] = {}
end
for _, entry in fs.list(ctx, directory) do
    local name = string.match(entry.name, "^(.+)%.luau$")
    if name ~= nil then
        local job = toml.decode(fs.read(ctx, `{directory}/cases/{name}.toml`)).job
        local group = if type(job) == "string" then rows[job] else nil
        if group == nil then
            error(`cases/{name}.toml: job must be one of: {table.concat(JOBS, ", ")}`)
        end
        local about = header(name)
        local cells = {`[{name}]({name}.luau)`, about.purpose, `\`{about.usage}\``, about.replaces}
        for index, cell in cells do
            cells[index] = string.gsub(cell, "|", "\\|")
        end
        table.insert(group, `| {table.concat(cells, " | ")} |`)
    end
end

local index: {string} = {}
for _, job in JOBS do
    if #rows[job] > 0 then
        table.insert(index, `\n## {job}\n\n| Script | What it does | Command | Replaces |\n| --- | --- | --- | --- |`)
        table.insert(index, table.concat(rows[job], "\n"))
    end
end

local readme = `{directory}/README.md`
local text = string.gsub(fs.read(ctx, readme), "\r\n", "\n")
local _, first = string.find(text, START, 1, true)
local last = string.find(text, END, 1, true)
if first == nil or last == nil then
    error(`{readme} needs the lines {START}and {END}`)
end
local updated = `{string.sub(text, 1, first)}{table.concat(index, "\n")}\n\n{string.sub(text, last)}`
if updated == text then
    return
elseif check then
    error(`{readme} is out of date. Run: fino scripts/cookbook-index.luau`)
end
fs.write(ctx, readme, updated)
io.write_line(ctx, `updated {readme}`)
