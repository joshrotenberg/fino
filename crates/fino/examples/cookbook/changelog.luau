--!strict
-- fino: script
-- Write a Markdown changelog of the commits since the last tag, grouped by Conventional Commits type.
-- Without a tag it covers all commits.
-- Exits with 1 when Git fails, such as for a SINCE that does not exist.
-- Usage: fino changelog.luau [SINCE]
-- Replaces: `git log --format='- %s (%h)' "$(git describe --tags --abbrev=0)..HEAD" | sort` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function git(...: string): string
    -- 16 MiB is the most that Fino captures. The default of 1 MiB is too small for a large repository.
    local result = process.run(ctx, {"git", ...}, {max_output = 16 * 1024 * 1024})
    if not result.success then
        process.exit(ctx, 1, `git {(...)} failed: {string.match(result.stderr or "", "[^\n]*")}`)
    end
    return result.stdout or ""
end

-- git describe fails when there are no tags yet. git log below reports any other problem.
local described = process.run(ctx, {"git", "describe", "--tags", "--abbrev=0"})
local newest = if described.success then string.split(described.stdout or "", "\n")[1] else ""
local since = argv[1] or newest
local range = if since == "" then "HEAD" else `{since}..HEAD`

local titles: {[string]: string} = {feat = "Features", fix = "Fixes", perf = "Performance", docs = "Documentation"}
local order = {"Breaking changes", "Features", "Fixes", "Performance", "Documentation", "Other"}
local groups: {[string]: {string}} = {}
for _, title in order do
    groups[title] = {}
end

-- NUL cannot appear in a commit message, so it separates fields and commits.
local log = git("log", "--no-merges", "--no-show-signature", "-z", "--format=%h%x00%s%x00%b", range, "--")
local fields = string.split(log, "\0")
for index = 1, #fields - 2, 3 do
    local hash, subject, body = fields[index], fields[index + 1], fields[index + 2]
    -- The middle is the optional scope and "!", as in feat(api)!: text.
    local kind, middle, text = string.match(subject, "^(%a+)([^:%s]*): (.+)$")
    local scope = string.match(middle or "", "^%((.+)%)!?$")
    local title = titles[kind or ""] or "Other"
    if string.match(middle or "", "!$") or string.find("\n" .. body, "\nBREAKING[ -]CHANGE: ") then
        title = "Breaking changes"
    end
    local shown = if title == "Other" then subject elseif scope then `**{scope}:** {text}` else text or subject
    table.insert(groups[title], `- {shown} ({hash})`)
end

io.write_line(ctx, if since == "" then "## All changes" else `## Changes since {since}`)
for _, title in order do
    if #groups[title] > 0 then
        io.write_line(ctx, `\n### {title}\n\n{table.concat(groups[title], "\n")}`)
    end
end
