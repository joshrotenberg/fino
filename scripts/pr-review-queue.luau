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

local function fetchRows(ctx: process.Context, endpoint: string, filter: string): {unknown}
    local result = process.run(ctx, {
        "gh", "api", "--hostname", "github.com", "--method", "GET", "--paginate",
        endpoint, "--jq", filter,
    }, {["timeout-ms"] = 30_000, env = {GH_PROMPT_DISABLED = "1"}})
    if not result.success then
        local diagnostic = (result.stderr or ""):gsub("%s+$", "")
        error(("gh exited with status %d: %s"):format(result.status, diagnostic))
    end
    local output = assert(result.stdout, "gh output was not captured")
    assert(output:find("%S"), "gh returned no pages for " .. endpoint)
    local rows: {unknown} = {}
    for line in output:gmatch("[^\r\n]+") do
        local page = json.decode(line)
        assert(type(page) == "table" and json.is_array(page), "expected a GitHub page")
        for _, row in ipairs(page :: {unknown}) do
            table.insert(rows, row)
        end
    end
    return rows
end

type Decision = {kind: string, head: string?, owner: string, url: string}

-- Filter before capture. A large ordinary conversation must not spend Fino's
-- command-output budget. Include recognizable misspellings of the separator so
-- that a malformed hold cannot silently leave an earlier clearance in effect.
local handoffFilter = [=[
[.[] | select(.author_association == "OWNER" or .author_association == "MEMBER" or .author_association == "COLLABORATOR")
 | (.body | split("\n")[0]) as $header
 | select($header | test("(?i)^\\s*fino\\s+queue(?:\\s*:|.*\\|)"))
 | {header: $header, url: .html_url}]
]=]

local function readDecisions(ctx: process.Context, number: number): ({Decision}, boolean)
    local endpoint = ("repos/joshrotenberg/fino/issues/%d/comments?per_page=100"):format(number)
    local decisions: {Decision} = {}
    local hasClearance = false
    for _, value in fetchRows(ctx, endpoint, handoffFilter) do
        assert(type(value) == "table", "expected a PR comment")
        local row = value :: {[string]: unknown}
        assert(type(row.header) == "string" and type(row.url) == "string", "invalid queue comment")
        local kind, head, owner = row.header:match("^Fino queue: (%a+) (%x+) | (.-)%s*$")
        if (kind == "hold" or kind == "clear" or kind == "discuss") and head and #head == 40
            and owner and owner:find("%S") and not owner:find("%c") then
            local decision: Decision = {kind = kind, head = head:lower(), owner = owner, url = row.url}
            table.insert(decisions, decision)
            if kind == "clear" then hasClearance = true end
        else
            local invalid: Decision = {kind = "invalid", head = nil, owner = "coordinator", url = row.url}
            table.insert(decisions, invalid)
        end
    end
    return decisions, hasClearance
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

local function queueLine(pull: PullRequest, decisions: {Decision}?): string
    local decision = if decisions then decisionFor(pull, decisions) else nil
    local state = if pull.isDraft then "draft" else "open"
    local action = if pull.isDraft then "await handoff" else "needs review"
    local owner = if pull.isDraft then "PR owner" else "coordinator"
    if not decisions then
        action, owner = "refresh queue", "coordinator"
    elseif decision then
        if decision.kind == "invalid" then
            action, owner = "correct handoff", decision.owner
        elseif decision.head ~= pull.headRefOid:lower() then
            action = "needs fresh review"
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
    for _, value in fetchRows(ctx, "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100",
        "[.[] | {number, isDraft: .draft, title, headRefOid: .head.sha}]") do
        table.insert(pulls, readPullRequest(value))
    end
    table.sort(pulls, function(left: PullRequest, right: PullRequest)
        return left.number < right.number
    end)

    return pulls
end

local function main(ctx: ioTypes.OutputContext & process.Context, argv: process.Args)
    assert(#argv == 0, "usage: fino scripts/pr-review-queue.luau")
    local pulls = openPulls(ctx)
    local histories: {[number]: {Decision}} = {}
    local recheck: {number} = {}
    for _, pull in pulls do
        local history, hasClearance = readDecisions(ctx, pull.number)
        histories[pull.number] = history
        if hasClearance then table.insert(recheck, pull.number) end
    end
    -- Refresh potential clearances after the initial scan, including approvals
    -- for a different SHA that could become current in the final head lookup.
    for _, number in recheck do histories[number] = readDecisions(ctx, number) end
    -- Select the decision against the head and draft status after all comment
    -- reads. A PR opened during the scan still needs its first comment read.
    if #pulls > 0 then pulls = openPulls(ctx) end
    if #pulls == 0 then
        io["write-line"](ctx, "No open pull requests.")
        return
    end
    local lines: {string} = {}
    for _, pull in pulls do table.insert(lines, queueLine(pull, histories[pull.number])) end
    for _, line in lines do io["write-line"](ctx, line) end
end

return {main = main}
