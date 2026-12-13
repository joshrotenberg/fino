--!strict
local io = require("@fino/io")
local ioTypes = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")

type PullRequest = {number: number, isDraft: boolean, title: string, headRefOid: string}

local function readPullRequest(value: unknown): PullRequest
    assert(type(value) == "table", "expected a pull request object")
    local row = value :: {[string]: unknown}
    local number = row.number
    local isDraft = row.isDraft
    local title = row.title
    local head = row.headRefOid
    assert(type(number) == "number" and number > 0 and number % 1 == 0, "invalid pull request number")
    assert(type(isDraft) == "boolean", "missing pull request draft status")
    assert(type(title) == "string", "missing pull request title")
    assert(type(head) == "string" and #head == 40 and head:match("^%x+$") ~= nil, "invalid pull request head SHA")
    return {number = number, isDraft = isDraft, title = title, headRefOid = head}
end

local function fetch(ctx: process.Context, command: process.Args, missingNode: string?): string
    local result = process.run(ctx, command, {["timeout-ms"] = 30_000, env = {GH_PROMPT_DISABLED = "1"}})
    if not result.success then
        local diagnostic = (result.stderr or ""):gsub("%s+$", "")
        if missingNode and diagnostic == "gh: Could not resolve to a node with the global id of '" .. missingNode .. "'" then
            return "null"
        end
        error(("gh exited with status %d: %s"):format(result.status, diagnostic))
    end
    local output = assert(result.stdout, "gh output was not captured")
    assert(output:find("%S"), "gh returned no pages")
    return output
end

type Decision = {kind: string, head: string?, owner: string, url: string, header: string, id: string}
type History = {decisions: {Decision}, cursor: string?}

local commentsQuery = [[
query QueueComments($number: Int!, $after: String) {
  repository(owner: "joshrotenberg", name: "fino") {
    pullRequest(number: $number) {
      comments(first: 100, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes { id body author_association: authorAssociation html_url: url }
      }
    }
  }
}
]]

-- Filter before capture. A large ordinary conversation must not spend Fino's
-- command-output budget. Include recognizable misspellings of the separator so
-- that a malformed hold cannot silently leave an earlier clearance in effect.
local handoffFilter = [=[
.data.repository.pullRequest.comments
| {more: .pageInfo.hasNextPage, cursor: .pageInfo.endCursor, rows: [.nodes[] | select(.author_association == "OWNER" or .author_association == "MEMBER" or .author_association == "COLLABORATOR")
 | (.body | split("\n")[0]) as $header
 | select($header | test("(?i)^[[:space:]\\p{Z}\\x{85}]*fino[[:space:]\\p{Z}\\x{85}]+queue(?:[[:space:]\\p{Z}\\x{85}]*:|.*\\|)"))
 | {header: ($header | if length <= 512 and (test("\\|[[:space:]\\p{Z}\\x{85}]*$") | not) then . else "" end), url: .html_url, id}]}
]=]

local function readDecisions(ctx: process.Context, number: number): (History, boolean)
    local decisions: {Decision} = {}
    local hasClearance = false
    local cursor: string? = nil
    local seen: {[string]: boolean} = {}
    while true do
        -- Continue after the last comment GitHub returned. Earlier deletions
        -- must not shift a later hold into a numbered page we already read.
        local command = {"gh", "api", "--hostname", "github.com", "graphql", "--method", "POST",
            "-f", "query=" .. commentsQuery, "-F", "number=" .. tostring(number), "--jq", handoffFilter}
        if cursor then
            table.insert(command, "-f")
            table.insert(command, "after=" .. cursor)
        end
        local result = json.decode(fetch(ctx, command))
        assert(type(result) == "table", "expected a comment page")
        local data = result :: {[string]: unknown}
        assert(type(data.more) == "boolean" and type(data.rows) == "table" and json.is_array(data.rows), "invalid comment page")
        for _, value in data.rows :: {unknown} do
            assert(type(value) == "table", "expected a PR comment")
            local row = value :: {[string]: unknown}
            assert(type(row.header) == "string" and type(row.url) == "string" and type(row.id) == "string", "invalid queue comment")
            local kind, head, owner = row.header:match("^Fino queue: (%a+) (%x+) | (.-)%s*$")
            if (kind == "hold" or kind == "clear" or kind == "discuss") and head and #head == 40
                and owner and owner:find("%S") and not owner:find("%c") then
                local decision: Decision = {kind = kind, head = head:lower(), owner = owner, url = row.url, header = row.header, id = row.id}
                table.insert(decisions, decision)
                if kind == "clear" then hasClearance = true end
            else
                local invalid: Decision = {kind = "invalid", head = nil, owner = "coordinator", url = row.url, header = row.header, id = row.id}
                table.insert(decisions, invalid)
            end
        end
        if not data.more then
            return {decisions = decisions, cursor = if type(data.cursor) == "string" then data.cursor else cursor}, hasClearance
        end
        local nextCursor = data.cursor
        assert(type(nextCursor) == "string" and #nextCursor > 0 and not seen[nextCursor], "invalid comment continuation")
        seen[nextCursor] = true
        cursor = nextCursor
    end
end

local function decisionFor(pull: PullRequest, decisions: {Decision}): Decision?
    local current: Decision? = nil
    -- GitHub returns comments in ascending ID order. A malformed handoff
    -- supersedes earlier clearance until a valid decision for this head arrives.
    for _, decision in decisions do
        if decision.kind == "invalid" or decision.head == pull.headRefOid:lower() then current = decision end
    end
    local latest = decisions[#decisions]
    return current or latest
end

-- GitHub timestamps have one-second precision. Treat edits in the reference
-- second as concurrent, including when they precede the history request.
local months: {[string]: string} = {Jan="01", Feb="02", Mar="03", Apr="04", May="05", Jun="06",
    Jul="07", Aug="08", Sep="09", Oct="10", Nov="11", Dec="12"}
local function githubTime(ctx: process.Context): string
    local headers = fetch(ctx, {"gh", "api", "--hostname", "github.com", "--method", "HEAD", "--include",
        "repos/joshrotenberg/fino"})
    for line in headers:gmatch("[^\r\n]+") do
        local day, month, year, hms = line:match("^[Dd]ate: %a+, (%d%d) (%a+) (%d%d%d%d) (%d%d:%d%d:%d%d) GMT$")
        if day and month and year and hms and months[month] then
            return ("%s-%s-%sT%sZ"):format(year, months[month], day, hms)
        end
    end
    error("missing GitHub response date")
end

-- Check the decision, PR state and newest comment in the same GitHub response.
local confirmationQuery = [[
query QueueConfirmation($number: Int!, $id: ID!) {
  repository(owner: "joshrotenberg", name: "fino") {
    pullRequest(number: $number) {
      state isDraft headRefOid comments(last: 1) { pageInfo { endCursor } }
      edited: comments(first: 1, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { updatedAt } }
    }
  }
  node(id: $id) { ... on IssueComment { body authorAssociation } }
}
]]
local confirmationFilter = [[
.data | .repository.pullRequest as $pr | {state: $pr.state, head: $pr.headRefOid, draft: $pr.isDraft,
    cursor: $pr.comments.pageInfo.endCursor, updated: $pr.edited.nodes[0].updatedAt, role: .node.authorAssociation,
    header: ((.node.body // "") | split("\n")[0] | if length <= 512 then . else "" end)}
]]

local function confirmClearance(ctx: process.Context, pull: PullRequest, decision: Decision, cursor: string?, since: string?): boolean
    if not cursor or not since then return false end
    local command = {"gh", "api", "--hostname", "github.com", "graphql", "--method", "POST",
        "-f", "query=" .. confirmationQuery, "-F", "number=" .. tostring(pull.number),
        "-f", "id=" .. decision.id, "--jq", confirmationFilter}
    local result = json.decode(fetch(ctx, command, decision.id))
    if result == json.null then return false end
    assert(type(result) == "table", "invalid clearance confirmation")
    local row = result :: {[string]: unknown}
    return row.state == "OPEN" and row.head == pull.headRefOid and row.draft == pull.isDraft
        and type(row.updated) == "string" and row.updated < since
        and row.cursor == cursor and row.header == decision.header
        and (row.role == "OWNER" or row.role == "MEMBER" or row.role == "COLLABORATOR")
end

local function queueLine(ctx: process.Context, pull: PullRequest, history: History?, since: string?): string
    local decision = if history then decisionFor(pull, history.decisions) else nil
    local state = if pull.isDraft then "draft" else "open"
    local action = if pull.isDraft then "await handoff" else "needs review"
    local owner = if pull.isDraft then "PR owner" else "coordinator"
    if not history then
        action, owner = "refresh queue", "coordinator"
    elseif decision then
        if decision.kind == "invalid" then
            action, owner = "correct handoff", decision.owner
        elseif decision.head ~= pull.headRefOid:lower() then
            action = "needs fresh review"
        elseif decision.kind == "clear" and not confirmClearance(ctx, pull, decision, history.cursor, since) then
            action, owner = "refresh queue", "coordinator"
        elseif decision.kind == "clear" and pull.isDraft then
            action = "mark ready"
        else
            action = if decision.kind == "hold" then "held for fix"
                elseif decision.kind == "discuss" then "await decision"
                else "cleared for merge"
            owner = decision.owner
        end
    end
    return table.concat({
        ("#%d"):format(pull.number), state, pull.headRefOid, json.encode(pull.title), action, owner,
        if decision and decision.head then decision.head else "-", if decision then decision.url else "-",
    }, "\t")
end

local function openPulls(ctx: process.Context): {PullRequest}
    local pulls: {PullRequest} = {}
    local output = fetch(ctx, {"gh", "api", "--hostname", "github.com", "--method", "GET", "--paginate",
        "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100",
        "--jq", "[.[] | {number, isDraft: .draft, title, headRefOid: .head.sha}]"})
    for line in output:gmatch("[^\r\n]+") do
        local page = json.decode(line)
        assert(type(page) == "table" and json.is_array(page), "expected a GitHub page")
        for _, value in page :: {unknown} do table.insert(pulls, readPullRequest(value)) end
    end
    table.sort(pulls, function(left: PullRequest, right: PullRequest)
        return left.number < right.number
    end)

    return pulls
end

local function main(ctx: ioTypes.OutputContext & process.Context, argv: process.Args)
    assert(#argv == 0, "usage: fino scripts/pr-review-queue.luau")
    local pulls = openPulls(ctx)
    local histories: {[number]: History} = {}
    local recheck: {number} = {}
    for _, pull in pulls do
        local history, hasClearance = readDecisions(ctx, pull.number)
        histories[pull.number] = history
        if hasClearance then table.insert(recheck, pull.number) end
    end
    -- Refresh potential clearances after the initial scan, including approvals
    -- for a different SHA that could become current in the final head lookup.
    local since = if #recheck > 0 then githubTime(ctx) else nil
    for _, number in recheck do histories[number] = readDecisions(ctx, number) end
    -- Select the decision against the head and draft status after all comment
    -- reads. A PR opened during the scan still needs its first comment read.
    pulls = openPulls(ctx)
    if #pulls == 0 then
        io["write-line"](ctx, "No open pull requests.")
        return
    end
    local lines: {string} = {}
    for _, pull in pulls do table.insert(lines, queueLine(ctx, pull, histories[pull.number], since)) end
    for _, line in lines do io["write-line"](ctx, line) end
end

return {main = main}
