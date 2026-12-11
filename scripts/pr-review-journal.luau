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

local function reserve(ctx: host.Context, file: string, root: string)
    outside(file, root)
    assert(not fs.metadata(ctx, file), "journal already exists; use --resume")
    task.scope(ctx, function(scope)
        local staged = fs.temp_file(ctx, scope, path.dirname(ctx, file))
        sqlite.with_open(ctx, staged, function(db)
            journal.initialize(db)
            db:execute([[CREATE TABLE review (singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                root TEXT NOT NULL, pr INTEGER NOT NULL, base TEXT NOT NULL, head TEXT NOT NULL, document TEXT NOT NULL)]])
        end)
        -- copy_file publishes with persist_noclobber, including when another starter won the race.
        fs.copy_file(ctx, staged, file)
    end)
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

local function existingFile(ctx: host.Context, file: string)
    local meta = fs.metadata(ctx, file)
    assert(meta and meta.kind == "file", "saved review journal is missing")
    assert(meta.links == 1, "review journal must have a single filesystem link")
    for _, suffix in {"-journal", "-wal", "-shm"} do
        local sidecar = fs.metadata(ctx, file .. suffix)
        assert(not sidecar or (sidecar.kind == "file" and sidecar.links == 1), "invalid review journal sidecar")
    end
end

local function save(ctx: host.Context, file: string, review: Review)
    existingFile(ctx, file)
    sqlite.with_open(ctx, file, function(db)
        db:transaction(function(tx)
            tx:execute("INSERT INTO session VALUES (1, ?)", {review.thread})
            tx:execute("INSERT INTO review VALUES (1, ?, ?, ?, ?, ?)",
                {review.root, review.pr, review.base, review.head, review.document})
        end)
    end)
end

local function readReceipt(db: sqlite.Reader): Review
    local row = assert(db:query([[
        SELECT id, root, pr, base, head, document FROM session JOIN review USING (singleton)
    ]]).rows[1], "journal has no completed review receipt")
    return {thread = row[1] :: string, root = row[2] :: string, pr = row[3] :: number,
        base = row[4] :: string, head = row[5] :: string, document = row[6] :: string}
end

local function inspect(ctx: host.Context, file: string): Review
    existingFile(ctx, file)
    -- Before accepting the receipt, even rollback recovery or WAL sidecar creation must
    -- be confined to private files. Never restore these copies over the source.
    local review: Review? = nil
    task.scope(ctx, function(scope)
        local directory = fs.temp_dir(ctx, scope, "/tmp")
        local copy = directory .. "/receipt.sqlite3"
        fs.copy_file(ctx, file, copy)
        for _, suffix in {"-wal", "-journal"} do
            if fs.metadata(ctx, file .. suffix) then fs.copy_file(ctx, file .. suffix, copy .. suffix) end
        end
        sqlite.with_open(ctx, copy, function(db) db:query("SELECT id FROM session") end)
        review = sqlite.with_read_only(ctx, copy, readReceipt)
    end)
    return assert(review)
end

local function reopen(ctx: host.Context, file: string, expected: Review)
    existingFile(ctx, file)
    if fs.metadata(ctx, file .. "-journal") then
        sqlite.with_open(ctx, file, function(db) db:query("SELECT id FROM session") end)
    end
    local actual = sqlite.with_read_only(ctx, file, readReceipt)
    assert(actual.root == expected.root and actual.pr == expected.pr and actual.base == expected.base
        and actual.head == expected.head and actual.thread == expected.thread and actual.document == expected.document,
        "review receipt changed during validation")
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
    existingFile(ctx, file)
    local added = 0
    task.with_timeout(ctx, 60, function()
        task.scope(ctx, function(scope)
            local launch = fs.temp_dir(ctx, scope, "/tmp")
            local child = process.spawn(ctx, scope, {reviewer, "app-server", "--disable", "plugins"}, {cwd = launch})
            scope.spawn(function() while child.read_stderr() do end end)
            local send, receive = rpc.stdio(child, 16 * 1024 * 1024)
            local request = rpc.connect("fino_review_history", send, receive, function(message)
                assert(message.id == nil, "unexpected Codex history request")
            end)
            local run = savedRun(ctx, file, request, review.thread)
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
            if first then
                journal.checkpoint_first(ctx, file, checkedPage, review.thread, run)
                added = 1
            else
                added = journal.catch_up(ctx, file, checkedPage, review.thread, run)
                sqlite.with_open(ctx, file, function(db)
                    local row = assert(db:query([[SELECT text FROM events WHERE run_id = ? AND item_id = ?]],
                        {run.id, terminal.item.id}).rows[1], "missing terminal review item")
                    local text = row[1]
                    assert(type(text) == "string" and text:match("^%s*(.-)%s*$") == review.document:match("^%s*(.-)%s*$"),
                        "stored terminal item disagrees with the saved review result")
                end)
            end
            child.close_stdin()
            assert(child.wait().success, "Codex history reader failed")
        end)
    end)
    return added
end

return {file_path = filePath, outside = outside, reserve = reserve, execute = execute, save = save, inspect = inspect, reopen = reopen, import = import}
