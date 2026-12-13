--!strict
local io = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")
local test = require("@fino/test")
local queue = require("./pr-review-queue")

local pulls = "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100"
local function comments(number: number): string
    return "number=" .. tostring(number)
end

type Reply = {stdout: string, failure: string?, later: string?}
local function context(replies: {[string]: Reply}, refreshed: string?, projection: process.Context?): (io.OutputContext & process.Context, {string})
    local lines: {string} = {}
    local reads: {[string]: number} = {}
    local observed: {[string]: {header: string, role: string}} = {}
    local cursors: {[string]: string} = {}
    return {
        io = {
            ["write-line"] = function(line: string)
                table.insert(lines, line)
            end,
        },
        process = {
            run = function(argv: process.Args): process.RunResult
                test.equal(table.concat(argv, " ", 1, 4), "gh api --hostname github.com")
                if argv[6] == "HEAD" then
                    return {success = true, status = 0, stdout = "HTTP/2.0 200 OK\r\nDate: Sun, 13 Dec 2026 21:54:50 GMT\r\n",
                        ["stdin-bytes"] = 0, ["stdin-complete"] = true}
                end
                if argv[9] and argv[9]:find("query QueueConfirmation", 1, true) then
                    local confirmation = replies[argv[13]]
                    if not confirmation then
                        local saved = assert(observed[argv[11] .. "/" .. argv[13]])
                        local inventory = refreshed or replies[pulls].stdout
                        for line in inventory:gmatch("[^\r\n]+") do
                            for _, pull in json.decode(line) :: {any} do
                                if comments(pull.number) == argv[11] then
                                    confirmation = {failure = nil, stdout = json.encode({state = "OPEN", head = pull.headRefOid, draft = pull.isDraft,
                                        updated = "2026-12-13T21:54:49Z", cursor = cursors[argv[11]], role = saved.role, header = saved.header})}
                                end
                            end
                        end
                    end
                    assert(confirmation, "missing confirmation fixture")
                    return {success = not confirmation.failure, status = if confirmation.failure then 1 else 0,
                        stdout = confirmation.stdout, stderr = confirmation.failure, ["stdin-bytes"] = 0, ["stdin-complete"] = true}
                end
                local listing = argv[5] == "--method"
                local key = if listing then argv[8] else argv[11]
                local page = 1
                if listing then
                    test.equal(table.concat(argv, " ", 5, 7), "--method GET --paginate")
                else
                    test.equal(table.concat(argv, " ", 5, 8), "graphql --method POST -f")
                    assert(argv[9]:find("query QueueComments", 1, true) and argv[9]:find("after: $after", 1, true))
                    if argv[15] then page = assert(tonumber(argv[15]:match("^after=after%-item%-(%d+)$"))) + 1 end
                end
                local reply = assert(replies[key], "unexpected resource: " .. key)
                if page == 1 then reads[key] = (reads[key] or 0) + 1 end
                local repeated = reads[key] > 1
                local stdout = if repeated and reply.later then reply.later else reply.stdout
                if listing then
                    if repeated and refreshed then stdout = refreshed end
                else
                    local parts = stdout:gsub("%s+$", ""):split("\n")
                    local entries = parts[page] or "[]"
                    local more = page < #parts
                    local cursor = "after-item-" .. tostring(page)
                    cursors[key] = cursor
                    for _, row in json.decode(entries) :: {any} do
                        observed[key .. "/id=" .. row.id] = {header = row.header or row.body, role = row.author_association or "OWNER"}
                    end
                    if projection then
                        local info = json.encode({hasNextPage = more, endCursor = cursor})
                        local raw = ('{"data":{"repository":{"pullRequest":{"comments":{"pageInfo":%s,"nodes":%s}}}}}'):format(info, entries)
                        return process.run(projection, {"jq", "-c", argv[13]}, {input = raw})
                    end
                    stdout = ('{"more":%s,"cursor":"%s","rows":%s}'):format(tostring(more), cursor, entries)
                end
                return {
                    success = not reply.failure,
                    status = if reply.failure then 1 else 0,
                    stdout = stdout,
                    stderr = reply.failure,
                    ["stdin-bytes"] = 0,
                    ["stdin-complete"] = true,
                }
            end,
        },
    }, lines
end

local head = "a0123456789bcdefa0123456789bcdefa0123456"
local previous = "fedcba9876543210fedcba9876543210fedcba98"

local function page(number: number, draft: boolean, sha: string, title: string): string
    return json.encode({{number = number, isDraft = draft, title = title, headRefOid = sha}})
end

local function url(number: number, id: number): string
    return ("https://github.com/joshrotenberg/fino/pull/%d#issuecomment-%d"):format(number, id)
end

local function comment(number: number, id: number, kind: string, sha: string, owner: string): string
    local header = ("Fino queue: %s %s | %s"):format(kind, sha, owner)
    return json.encode({{header = header, url = url(number, id), id = tostring(id)}})
end

return {
    ["reports an empty queue"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n"}})
        queue.main(ctx, {})
        test.equal(table.concat(lines, "\n"), "No open pull requests.")
    end,
    ["notices a PR opened during an initially empty scan"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]"}}, page(1, false, head, "New"))
        queue.main(ctx, {})
        test.equal(lines[1], ('#1\topen\t%s\t"New"\trefresh queue\tcoordinator\t-\t-'):format(head))
    end,
    ["reports unreviewed, held, replaced, cleared and discussion-only heads"] = function()
        local ctx, lines = context({
            [pulls] = {stdout = table.concat({
                page(5, true, head, "Discuss\tthis"), page(2, false, head, "Held"),
                page(3, false, head, "Updated"), page(1, false, head, "New 🔧"), page(4, false, head, "Fixed"),
            }, "\n")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "hold", head, "CLI worker")},
            [comments(3)] = {stdout = comment(3, 1, "hold", previous, "CLI worker")},
            [comments(4)] = {stdout = table.concat({
                comment(4, 1, "hold", head, "CLI worker"),
                comment(4, 2, "clear", head, "merge coordinator"),
                comment(4, 3, "hold", previous, "other worker"),
            }, "\n")},
            [comments(5)] = {stdout = comment(5, 1, "discuss", head, "maintainer")},
        })
        queue.main(ctx, {})
        test.equal(#lines, 5)
        test.equal(lines[1], ('#1\topen\t%s\t"New 🔧"\tneeds review\tcoordinator\t-\t-'):format(head))
        test.equal(lines[2], ('#2\topen\t%s\t"Held"\theld for fix\tCLI worker\t%s\t%s'):format(head, head, url(2, 1)))
        test.equal(lines[3], ('#3\topen\t%s\t"Updated"\tneeds fresh review\tcoordinator\t%s\t%s'):format(head, previous, url(3, 1)))
        test.equal(lines[4], ('#4\topen\t%s\t"Fixed"\tcleared for merge\tmerge coordinator\t%s\t%s'):format(head, head, url(4, 2)))
        test.equal(lines[5], ('#5\tdraft\t%s\t"Discuss\\tthis"\tawait decision\tmaintainer\t%s\t%s'):format(head, head, url(5, 1)))
    end,
    ["keeps drafts out of the merge queue and never clears a replacement head"] = function()
        local ctx, lines = context({
            [pulls] = {stdout = page(1, true, head, "Draft") .. "\n" .. page(2, true, head, "Cleared draft") .. "\n" .. page(3, false, head, "Changed")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator")},
            [comments(3)] = {stdout = comment(3, 1, "clear", previous, "coordinator")},
        })
        queue.main(ctx, {})
        test.equal(lines[1], ('#1\tdraft\t%s\t"Draft"\tawait handoff\tPR owner\t-\t-'):format(head))
        test.equal(lines[2], ('#2\tdraft\t%s\t"Cleared draft"\tmark ready\tPR owner\t%s\t%s'):format(head, head, url(2, 1)))
        test.equal(lines[3], ('#3\topen\t%s\t"Changed"\tneeds fresh review\tcoordinator\t%s\t%s'):format(head, previous, url(3, 1)))
    end,
    ["selects decisions against heads after the scan"] = function()
        local function records(number: number): string
            return comment(number, 1, "clear", previous, "merger") .. "\n" .. comment(number, 2, "hold", head, "worker")
        end
        local ctx, lines = context({
            [pulls] = {stdout = page(1, false, previous, "Replaced") .. "\n" .. page(2, false, previous, "Closed")},
            [comments(1)] = {stdout = records(1)}, [comments(2)] = {stdout = records(2)},
        }, page(1, true, head, "Replaced") .. "\n" .. page(3, false, head, "New"))
        queue.main(ctx, {})
        test.equal(#lines, 2)
        test.equal(lines[1], ('#1\tdraft\t%s\t"Replaced"\theld for fix\tworker\t%s\t%s'):format(head, head, url(1, 2)))
        test.equal(lines[2], ('#3\topen\t%s\t"New"\trefresh queue\tcoordinator\t-\t-'):format(head))
    end,
    ["rechecks a candidate clearance for a same-head edit or withdrawal"] = function()
        local clear = comment(1, 1, "clear", head, "coordinator")
        for replacement, expected in {
            [comment(1, 1, "hold", head, "worker")] = "held for fix",
            [clear .. "\n" .. comment(1, 2, "hold", head, "worker")] = "held for fix",
            ["[]"] = "needs review",
        } do
            local ctx, lines = context({
                [pulls] = {stdout = page(1, false, head, "One")},
                [comments(1)] = {stdout = clear, later = replacement},
            })
            queue.main(ctx, {})
            test.equal(lines[1]:split("\t")[5], expected)
        end
    end,
    ["confirms clearance and the end of history together for open and draft PRs"] = function()
        local header = "Fino queue: clear " .. head .. " | merger"
        for _, draft in {false, true} do
            for _, confirmation in {
                {stdout = json.encode({state = "OPEN", head = head, draft = draft, updated = "2026-12-13T21:54:49Z", cursor = "after-item-1",
                    header = "Fino queue: hold " .. head .. " | worker", role = "OWNER"})},
                -- The clear is intact but a same-head hold was just appended.
                {stdout = json.encode({state = "OPEN", head = head, draft = draft, updated = "2026-12-13T21:54:49Z", cursor = "after-item-2",
                    header = header, role = "OWNER"})},
                -- Editing an old comment into a hold leaves both cursors intact.
                {stdout = json.encode({state = "OPEN", head = head, draft = draft, cursor = "after-item-1",
                    updated = "2026-12-13T21:54:50Z", header = header, role = "OWNER"})},
                {stdout = "", failure = "gh: Could not resolve to a node with the global id of '12'"},
            } :: {Reply} do
                local ctx, lines = context({
                    [pulls] = {stdout = page(1, draft, head, "One")}, [comments(1)] = {stdout = comment(1, 12, "clear", head, "merger")},
                    ["id=12"] = confirmation,
                })
                queue.main(ctx, {})
                test.equal(lines[1]:split("\t")[5], "refresh queue")
            end
        end
    end,
    ["keeps the previous cursor when the final comment page is deleted"] = function()
        local clear = comment(1, 1, "clear", head, "coordinator")
        local base, lines = context({[pulls] = {stdout = page(1, false, head, "One")},
            [comments(1)] = {stdout = clear .. "\n[]"}})
        local ctx = {io = base.io, process = {run = function(argv: process.Args, options: process.RunOptions?): process.RunResult
            if argv[15] == "after=after-item-1" then
                return {success = true, status = 0, stdout = '{"more":false,"cursor":null,"rows":[]}',
                    ["stdin-bytes"] = 0, ["stdin-complete"] = true}
            end
            return base.process.run(argv, options)
        end}}
        queue.main(ctx, {})
        test.equal(lines[1]:split("\t")[5], "cleared for merge")
    end,
    ["a comment deletion during recheck cannot skip the next hold"] = function()
        local base, lines = context({[pulls] = {stdout = page(1, false, head, "One")}})
        local ids: {number} = {}
        for id = 1, 101 do table.insert(ids, id) end
        local scans = 0
        local ctx = {
            io = base.io,
            process = {run = function(argv: process.Args, options: process.RunOptions?): process.RunResult
                if argv[5] ~= "graphql" then return base.process.run(argv, options) end
                local after = 0
                if argv[15] then
                    test.equal(argv[15], "after=cursor-for-id-100")
                    after = 100
                    if scans == 2 then table.remove(ids, 1) end
                else
                    scans += 1
                end
                local rows = {}
                local count = 0
                for _, id in ids do
                    if id <= after then continue end
                    count += 1
                    if count > 100 then break end
                    if id == 2 or id == 101 then
                        local action = if id == 2 then "clear" else "hold"
                        table.insert(rows, {header = ("Fino queue: %s %s | owner"):format(action, head), url = url(1, id), id = tostring(id)})
                    end
                end
                return {success = true, status = 0, stdout = json.encode({more = count > 100,
                    cursor = "cursor-for-id-100", rows = rows}), ["stdin-bytes"] = 0, ["stdin-complete"] = true}
            end},
        }
        queue.main(ctx, {})
        test.equal(scans, 2)
        test.equal(#ids, 100)
        test.equal(lines[1]:split("\t")[5], "held for fix")
        test.equal(lines[1]:split("\t")[8], url(1, 101))
    end,
    ["isolates a malformed handoff and accepts a later correction"] = function()
        local invalid = comment(2, 2, "hold", "bad", "worker")
        local held = comment(2, 4, "hold", head, "worker")
        local replies: {[string]: Reply} = {
            [pulls] = {stdout = page(1, false, head, "First") .. "\n" .. page(2, false, head, "Held")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator") .. "\n" .. invalid
                .. "\n" .. comment(2, 3, "clear", previous, "coordinator")},
        }
        local ctx, lines = context(replies)
        queue.main(ctx, {})
        test.equal(#lines, 2)
        test.equal(lines[2], ('#2\topen\t%s\t"Held"\tcorrect handoff\tcoordinator\t-\t%s'):format(head, url(2, 2)))
        replies[comments(2)].stdout ..= "\n" .. held
        local fixed, after = context(replies)
        queue.main(fixed, {})
        test.equal(after[2], ('#2\topen\t%s\t"Held"\theld for fix\tworker\t%s\t%s'):format(head, head, url(2, 4)))
    end,
    ["filters raw GitHub comments before capture and preserves malformed markers"] = function(host: process.Context)
        local function raw(header: string, role: string, id: number): {[string]: string}
            return {body = header, author_association = role, html_url = url(1, id), id = tostring(id)}
        end
        -- Run the actual --jq expression from the gh invocation on raw API input.
        for header, expected in {
            ["\u{a0}Fino queue: hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue: clear " .. head .. " | \u{a0}\u{2003}"] = "correct handoff",
            [" Fino queue: hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue; hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue： hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queuehold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue fixtures passed"] = "cleared for merge",
        } do
            local rows = {
                raw("Fino queue: clear " .. head .. " | coordinator", "OWNER", 1),
                raw(header, "COLLABORATOR", 2),
                raw("Fino queue: hold " .. head .. " | stranger", "CONTRIBUTOR", 3),
            }
            -- Ordinary comments can exceed the complete subprocess capture budget.
            for i = 1, 20 do table.insert(rows, raw(string.rep("x", 60000), "MEMBER", i + 3)) end
            local ctx, lines = context({
                [pulls] = {stdout = page(1, false, head, "One")}, [comments(1)] = {stdout = json.encode(rows)},
            }, nil, host)
            queue.main(ctx, {})
            test.equal(lines[1]:split("\t")[5], expected)
        end
    end,
    ["bounds marked comment pages and keeps oversized evidence until corrected"] = function(host: process.Context)
        local rows = {}
        for i = 1, 100 do
            table.insert(rows, {body = "Fino queue: clear " .. head .. " | " .. string.rep("x", 16000),
                author_association = "OWNER", html_url = url(1, i), id = tostring(i)})
        end
        local first = json.encode(rows)
        local last = json.encode({{body = "Fino queue: hold " .. head .. " | worker",
            author_association = "OWNER", html_url = url(1, 101), id = "101"}})
        for _, corrected in {false, true} do
            local pages = if corrected then first .. "\n" .. last else first
            local ctx, lines = context({[pulls] = {stdout = page(1, false, head, "One")}, [comments(1)] = {stdout = pages}}, nil, host)
            queue.main(ctx, {})
            local fields = lines[1]:split("\t")
            test.equal(fields[5], if corrected then "held for fix" else "correct handoff")
            test.equal(fields[8], url(1, if corrected then 101 else 100))
        end
    end,
    ["fails a gh error even when gh has already printed a page"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n", failure = "gh: Bad credentials\n"}})
        test.throws(function() queue.main(ctx, {}) end, "gh exited with status 1: gh: Bad credentials")
        test.equal(#lines, 0)
    end,
    ["fails malformed data and late comment errors before printing anything"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n{}\n"}})
        test.throws(function() queue.main(ctx, {}) end, "expected a GitHub page")
        test.equal(#lines, 0)
        local mixed, partial = context({
            [pulls] = {stdout = page(1, false, head, "First") .. "\n" .. page(2, false, head, "Last")},
            [comments(1)] = {stdout = "[]"}, [comments(2)] = {stdout = "[]", failure = "rate limited"},
        })
        test.throws(function() queue.main(mixed, {}) end, "rate limited")
        test.equal(#partial, 0)
    end,
}
