--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local path = require("@fino/path")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local task = require("@fino/task")
local rpc = require("../crates/fino/examples/codex-journal-rpc")
local journal = require("../crates/fino/examples/sqlite-agent-journal-store")

export type Review = {root: string, pr: number, base: string, head: string, document: string, thread: string}

local function reserve(ctx: host.Context, file: string, root: string)
    assert(not fs.metadata(ctx, file), "journal already exists; use --resume")
    local parent = process.run(ctx, {"/bin/pwd", "-P"}, {cwd = path.dirname(ctx, file), ["timeout-ms"] = 10_000})
    assert(parent.success, "journal parent directory is unavailable")
    local dir = (assert(parent.stdout):gsub("\n$", ""))
    assert(dir ~= root and dir:sub(1, #root + 1) ~= root .. "/", "journal must be outside the review checkout")
    sqlite.with_open(ctx, file, function(db)
        journal.initialize(db)
        db:execute([[CREATE TABLE review (singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            root TEXT NOT NULL, pr INTEGER NOT NULL, base TEXT NOT NULL, head TEXT NOT NULL, document TEXT NOT NULL)]])
    end)
end

local function threadId(events: string): string
    local id: string? = nil
    for line in events:gmatch("[^\n]+") do
        local event = json.decode(line) :: {type: string, thread_id: string?}
        if event.type == "thread.started" then
            assert(not id and type(event.thread_id) == "string" and #event.thread_id > 0, "invalid review thread identity")
            id = event.thread_id
        end
    end
    return assert(id, "Codex did not return a review thread ID")
end

local function save(ctx: host.Context, file: string, review: Review)
    sqlite.with_open(ctx, file, function(db)
        db:transaction(function(tx)
            tx:execute("INSERT INTO session VALUES (1, ?)", {review.thread})
            tx:execute("INSERT INTO review VALUES (1, ?, ?, ?, ?, ?)",
                {review.root, review.pr, review.base, review.head, review.document})
        end)
    end)
end

local function load(ctx: host.Context, file: string): Review
    local meta = fs.metadata(ctx, file)
    assert(meta and meta.kind == "file", "saved review journal is missing")
    return sqlite.with_open(ctx, file, function(db)
        local row = assert(db:query([[
            SELECT id, root, pr, base, head, document FROM session JOIN review USING (singleton)
        ]]).rows[1], "journal has no completed review receipt")
        return {thread = row[1] :: string, root = row[2] :: string, pr = row[3] :: number,
            base = row[4] :: string, head = row[5] :: string, document = row[6] :: string}
    end)
end

local function savedRun(ctx: host.Context, file: string, request: rpc.Request, thread: string): journal.Run
    local rows = sqlite.with_open(ctx, file, function(db)
        return db:query("SELECT id, cursor FROM runs WHERE ordinal = 1").rows
    end)
    if rows[1] then
        local cursor = rows[1][2]
        return {id = rows[1][1] :: string, cursor = if type(cursor) == "string" then cursor else nil}
    end
    -- exec emits a thread ID but no turn ID. Only bind an unambiguous completed turn.
    local page = request("thread/turns/list", {threadId = thread, itemsView = "notLoaded", limit = 2})
    local turns = page.data :: {{id: string, status: string}}
    assert(#turns == 1 and (page.nextCursor == nil or page.nextCursor == json.null)
        and turns[1].status == "completed" and type(turns[1].id) == "string" and #turns[1].id > 0,
        "expected exactly one completed turn in the review thread")
    local id = turns[1].id
    sqlite.with_open(ctx, file, function(db) db:execute("INSERT INTO runs VALUES (?, 1, NULL)", {id}) end)
    return {id = id}
end

local function import(ctx: host.Context, file: string, reviewer: string, review: Review, first: boolean): number
    local added = 0
    task.with_timeout(ctx, 60, function()
        task.scope(ctx, function(scope)
            local launch = fs.temp_dir(ctx, scope, "/tmp")
            local child = process.spawn(ctx, scope, {reviewer, "app-server", "--disable", "plugins"}, {cwd = launch})
            scope.spawn(function() while child.read_stderr() do end end)
            local send, receive = rpc.stdio(child)
            local request = rpc.connect("fino_review_history", send, receive, function(message)
                assert(message.id == nil, "unexpected Codex history request")
            end)
            local run = savedRun(ctx, file, request, review.thread)
            if first then
                journal.checkpoint_first(ctx, file, request, review.thread, run)
                added = 1
            else
                added = journal.catch_up(ctx, file, request, review.thread, run)
                sqlite.with_open(ctx, file, function(db)
                    local row = assert(db:query([[SELECT text FROM events WHERE run_id = ? AND kind = 'agentMessage'
                        ORDER BY position DESC LIMIT 1]], {run.id}).rows[1], "review history has no final message")
                    local text = row[1]
                    assert(type(text) == "string" and text:match("^%s*(.-)%s*$") == review.document:match("^%s*(.-)%s*$"),
                        "provider history disagrees with the saved review result")
                end)
            end
            child.close_stdin()
            assert(child.wait().success, "Codex history reader failed")
        end)
    end)
    return added
end

return {reserve = reserve, thread_id = threadId, save = save, load = load, import = import}
