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

local function filePath(ctx: host.Context, file: string): string
    assert(#file > 0 and file ~= ":memory:" and file:sub(1, 5) ~= "file:", "expected a durable filesystem path")
    local parent = process.run(ctx, {"/bin/pwd", "-P"}, {cwd = path.dirname(ctx, file), ["timeout-ms"] = 10_000})
    assert(parent.success, "journal parent directory is unavailable")
    local dir = (assert(parent.stdout):gsub("\n$", ""))
    return path.join(ctx, dir, assert(path.basename(ctx, file), "expected a journal filename"))
end

local function outside(file: string, root: string)
    local prefix = if root:sub(-1) == "/" then root else root .. "/"
    assert(file ~= root and file:sub(1, #prefix) ~= prefix, "journal must be outside the review checkout")
end

local function initialize(db: sqlite.Connection)
    journal.initialize(db)
    db:execute([[CREATE TABLE review (singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
        root TEXT NOT NULL, pr INTEGER NOT NULL, base TEXT NOT NULL, head TEXT NOT NULL, document TEXT NOT NULL)]])
end

local function execute(ctx: host.Context, command: {string}, options: process.SpawnOptions, prompt: string, timeout: number): string
    local id: string? = nil
    local errorTail = ""
    local status: process.ExitStatus? = nil
    task.with_timeout(ctx, timeout / 1000, function()
        task.scope(ctx, function(scope)
            local child = process.spawn(ctx, scope, command, options)
            scope.spawn(function()
                child.write(prompt)
                child.close_stdin()
            end)
            scope.spawn(function()
                while true do
                    local chunk = child.read_stderr()
                    if not chunk then break end
                    errorTail = (errorTail .. chunk):sub(-2048)
                end
            end)
            -- Codex writes one compact JSON record per line. Only thread.started is needed.
            -- Keep its short record; discard potentially multi-megabyte item bodies as they arrive.
            local line = ""
            local skipping = false
            while true do
                local chunk = child.read_stdout()
                if not chunk then break end
                local offset = 1
                while offset <= #chunk do
                    local stop = chunk:find("\n", offset, true)
                    if not skipping then
                        local part = chunk:sub(offset, if stop then stop - 1 else #chunk)
                        if #line + #part > 4096 then
                            assert((line .. part):match('^%s*{%s*"type"%s*:%s*"item%.'), "oversized Codex identity or status event")
                            skipping = true
                        else
                            line ..= part
                        end
                    end
                    if not stop then break end
                    if not skipping then
                        local event = json.decode(line) :: {type: string, thread_id: string?}
                        if event.type == "thread.started" then
                            assert(not id and type(event.thread_id) == "string" and #event.thread_id > 0,
                                "invalid review thread identity")
                            id = event.thread_id
                        end
                    end
                    line, skipping, offset = "", false, stop + 1
                end
            end
            assert(line == "" and not skipping, "incomplete Codex event stream")
            status = child.wait()
        end)
    end)
    local exit = assert(status)
    assert(exit.success, ("Codex reviewer exited with status %d: %s"):format(exit.status, errorTail))
    return assert(id, "Codex did not return a review thread ID")
end

local function save(db: sqlite.Connection, review: Review)
    db:transaction(function(tx)
        tx:execute("INSERT INTO session VALUES (1, ?)", {review.thread})
        tx:execute("INSERT INTO review VALUES (1, ?, ?, ?, ?, ?)",
            {review.root, review.pr, review.base, review.head, review.document})
    end)
end

local function readReceipt(query: (string) -> sqlite.Result): Review
    local row = assert(query([[
        SELECT id, root, pr, base, head, document FROM session JOIN review USING (singleton)
    ]]).rows[1], "journal has no completed review receipt")
    return {thread = row[1] :: string, root = row[2] :: string, pr = row[3] :: number,
        base = row[4] :: string, head = row[5] :: string, document = row[6] :: string}
end

local function findRun(db: sqlite.Connection, request: rpc.Request, thread: string): (journal.Run, boolean)
    local rows = db:query("SELECT id, cursor FROM runs WHERE ordinal = 1").rows
    if rows[1] then
        local cursor = rows[1][2]
        local id = rows[1][1] :: string
        if type(cursor) == "string" then return {id = id, cursor = cursor}, false end
        -- A saved empty recovery page can have a continuation before the first
        -- item. Keep its run pinned too. Older, unverified bindings have neither.
        if db:query("SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'page_checkpoints'").rows[1]
            and db:query("SELECT 1 FROM page_checkpoints WHERE run_id = ?", {id}).rows[1] then
            return {id = id}, false
        end
    end
    -- exec emits a thread ID but no turn ID. Only bind an unambiguous completed turn.
    local page = request("thread/turns/list", {threadId = thread, itemsView = "notLoaded", limit = 2})
    local turns = page.data :: {{id: string, status: string}}
    assert(#turns == 1 and (page.nextCursor == nil or page.nextCursor == json.null)
        and turns[1].status == "completed" and type(turns[1].id) == "string" and #turns[1].id > 0,
        "expected exactly one completed turn in the review thread")
    return {id = turns[1].id}, true
end

local function import(ctx: host.Context, db: sqlite.Connection, reviewer: string, review: Review, first: boolean): number
    local added = 0
    task.with_timeout(ctx, 60, function()
        task.scope(ctx, function(scope)
            local launch = fs.temp_dir(ctx, scope, "/tmp")
            local child = process.spawn(ctx, scope, {reviewer, "app-server", "--disable", "plugins"}, {
                cwd = launch, env = {TMPDIR = launch},
            })
            scope.spawn(function() while child.read_stderr() do end end)
            local send, receive = rpc.stdio(child, 16 * 1024 * 1024)
            local request = rpc.connect("fino_review_history", send, receive, function(message)
                assert(message.id == nil, "unexpected Codex history request")
            end)
            local run, unbound = findRun(db, request, review.thread)
            -- Compare with the current provider even on a zero-item retry. Reject a changed
            -- terminal page before handing it to catch_up for its atomic SQLite commit.
            local last = request("thread/items/list", {
                threadId = review.thread, turnId = run.id, sortDirection = "desc", limit = 1,
            })
            local terminal = assert((last.data :: {journal.ItemEntry})[1], "review turn is empty")
            local function matches(entry: journal.ItemEntry): boolean
                local text = entry.item.text
                return entry.turnId == run.id and entry.item.id == terminal.item.id and entry.item.type == "agentMessage"
                    and type(text) == "string" and text:match("^%s*(.-)%s*$") == review.document:match("^%s*(.-)%s*$")
            end
            assert(matches(terminal), "provider history disagrees with the saved review result")
            if unbound then
                db:execute([[INSERT INTO runs VALUES (?, 1, NULL)
                    ON CONFLICT(ordinal) DO UPDATE SET id = excluded.id]], {run.id})
            end
            local function checkedPage(method: string, params: {[string]: unknown}): {[string]: unknown}
                local page = request(method, params)
                local items = page.data :: {journal.ItemEntry}
                for _, entry in items do
                    if entry.item.id == terminal.item.id then
                        assert(matches(entry), "terminal review item changed during import")
                    end
                end
                if page.nextCursor == nil or page.nextCursor == json.null then
                    local final = items[#items]
                    assert((if final then final.item.id else run.cursor) == terminal.item.id,
                        "provider traversal ended before the final review item")
                end
                return page
            end
            -- Page requests may yield. Only the actual queries and commits borrow this handle.
            local function access<R...>(use: (sqlite.Connection) -> (R...)): (R...)
                return use(db)
            end
            if first then
                journal.checkpoint_first_with(access, checkedPage, review.thread, run)
                added = 1
            else
                added = journal.catch_up_with(access, checkedPage, review.thread, run)
                local row = assert(db:query([[SELECT text FROM events WHERE run_id = ? AND item_id = ?]],
                    {run.id, terminal.item.id}).rows[1], "missing terminal review item")
                local text = row[1]
                assert(type(text) == "string" and text:match("^%s*(.-)%s*$") == review.document:match("^%s*(.-)%s*$"),
                    "stored terminal item disagrees with the saved review result")
            end
            child.close_stdin()
            -- The server can flush notifications after its last response and before exit.
            while child.read_stdout() do end
            assert(child.wait().success, "Codex history reader failed")
        end)
    end)
    return added
end

return {file_path = filePath, outside = outside, initialize = initialize, execute = execute, save = save, read_receipt = readReceipt, import = import}
