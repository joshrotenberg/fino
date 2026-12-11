--!strict
local http = require("@fino/http")
local ioTypes = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local task = require("@fino/task")
local taskTypes = require("@fino/task-types")

type Context = sqlite.Context & process.SpawnContext & taskTypes.Context & http.Context & ioTypes.OutputContext
type Object = {[string]: unknown}
type Request = (method: string, params: Object) -> Object
type Item = {id: string, type: string, text: string?}
type ItemEntry = {turnId: string, item: Item}
type Run = {id: string, cursor: string?}
type Client = {
    request: Request,
    start_turn: (threadId: string, prompt: string) -> string,
    wait_turn: (threadId: string, runId: string) -> (),
    wait_gate: (runId: string) -> (),
}

local function object(value: unknown): Object
    assert(type(value) == "table", "expected a JSON object")
    return value :: Object
end

local function stdio(child: process.Child): ((string) -> (), () -> string)
    local pending = ""
    local function receive(): string
        while true do
            local newline = string.find(pending, "\n", 1, true)
            if newline then
                local line = string.sub(pending, 1, newline - 1)
                pending = string.sub(pending, newline + 1)
                return line
            end
            pending ..= assert(child.read_stdout(), "Codex closed stdio")
            assert(#pending <= 2 * 1024 * 1024, "Codex response exceeded the fixture limit")
        end
    end
    return function(data) child.write(data .. "\n") end, receive
end

local function connect(send: (string) -> (), receive: () -> string): Client
    local nextId = 0
    local completed: {[string]: Object} = {}
    local gateStarted: {[string]: boolean} = {}

    local function readMessage(): Object
        return object(json.decode(receive()))
    end

    local function observe(message: Object)
        if message.method == "turn/completed" then
            local event = object(message.params)
            local turn = object(event.turn)
            completed[turn.id :: string] = event
        elseif message.method == "item/started" then
            local event = object(message.params)
            local item = object(event.item)
            if item.type == "commandExecution" and string.find(tostring(item.command), "allow-finish", 1, true) then
                gateStarted[event.turnId :: string] = true
            end
        elseif message.method ~= nil and message.id ~= nil then
            error("unexpected Codex request " .. tostring(message.method))
        end
    end

    local function request(method: string, params: Object): Object
        nextId += 1
        send(json.encode({id = nextId, method = method, params = params}))
        while true do
            local message = readMessage()
            if message.id == nextId and message.method == nil then
                if message.error ~= nil then
                    error(method .. " failed: " .. json.encode(message.error))
                end
                return object(message.result)
            end
            observe(message)
        end
    end

    request("initialize", {
        clientInfo = {name = "fino_sqlite_journal", version = "0.1.0"},
        capabilities = {experimentalApi = true},
    })
    send('{"method":"initialized"}')

    local function startTurn(threadId: string, prompt: string): string
        local result = request("turn/start", {
            threadId = threadId,
            effort = "low",
            input = {{type = "text", text = prompt}},
        })
        return object(result.turn).id :: string
    end

    local function waitTurn(threadId: string, id: string)
        while completed[id] == nil do
            observe(readMessage())
        end
        local event = completed[id]
        local settled = object(event.turn)
        if event.threadId ~= threadId or settled.status ~= "completed" then
            error("Codex turn did not complete (" .. tostring(settled.status) .. "): " ..
                json.encode(settled.error or json.null))
        end
    end

    local function waitGate(id: string)
        while not gateStarted[id] do
            assert(completed[id] == nil, "Codex settled before starting the fixture gate")
            observe(readMessage())
        end
    end

    return {request = request, start_turn = startTurn, wait_turn = waitTurn, wait_gate = waitGate}
end

local function initialize(db: sqlite.Connection)
    db:transaction(function(tx)
        tx:execute("CREATE TABLE session (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), id TEXT NOT NULL)")
        tx:execute("CREATE TABLE runs (id TEXT PRIMARY KEY, ordinal INTEGER NOT NULL UNIQUE, cursor TEXT)")
        tx:execute([[
            CREATE TABLE events (
                run_id TEXT NOT NULL, item_id TEXT NOT NULL, position INTEGER NOT NULL,
                kind TEXT NOT NULL, text TEXT, payload TEXT NOT NULL,
                PRIMARY KEY (run_id, item_id), UNIQUE (run_id, position)
            )
        ]])
    end)
end

local function itemPage(request: Request, threadId: string, run: Run, limit: number): ({ItemEntry}, unknown)
    local result = request("thread/items/list", {
        threadId = threadId, turnId = run.id, sortDirection = "asc",
        cursor = if run.cursor then {type = "item", itemId = run.cursor} else nil, limit = limit,
    })
    return result.data :: {ItemEntry}, result.nextCursor
end

local function journalPage(ctx: sqlite.Context, path: string, request: Request,
    threadId: string, run: Run, limit: number): number
    local items, more = itemPage(request, threadId, run, limit)
    if #items == 0 then
        assert(more == nil or more == json.null, "empty page must end replay")
        return 0
    end

    local nextCursor = items[#items].item.id
    sqlite.with_open(ctx, path, function(db)
        db:transaction(function(tx)
            local total = assert(tx:query("SELECT count(*) FROM events WHERE run_id = ?", {run.id}).rows[1])[1]
            assert(type(total) == "number")
            local rows: {sqlite.Parameters} = {}
            for i, entry in items do
                assert(entry.turnId == run.id and entry.item.id ~= run.cursor, "replayed the cursor item")
                table.insert(rows, {
                    run.id, entry.item.id, total + i, entry.item.type, entry.item.text or sqlite.null,
                    json.encode(entry.item),
                })
            end
            assert(tx:execute([[
                UPDATE runs SET cursor = ? WHERE id = ? AND cursor IS ?
            ]], {nextCursor, run.id, run.cursor or sqlite.null}) == 1, "journal moved")
            assert(tx:execute_many("INSERT INTO events VALUES (?, ?, ?, ?, ?, ?)", rows) == #rows)
        end)
    end)
    run.cursor = nextCursor
    return #items
end

local function catchUp(ctx: sqlite.Context, path: string, request: Request, threadId: string, run: Run): number
    local total = 0
    while true do
        local count = journalPage(ctx, path, request, threadId, run, 16)
        if count == 0 then
            return total
        end
        total += count
    end
end

local function loadState(ctx: sqlite.Context, path: string): (string, {Run})
    return sqlite.with_open(ctx, path, function(db)
        local id = assert(db:query("SELECT id FROM session").rows[1])[1] :: string
        local runs: {Run} = {}
        for _, row in db:query("SELECT id, cursor FROM runs ORDER BY ordinal").rows do
            local cursor = row[2]
            table.insert(runs, {id = row[1] :: string, cursor = if type(cursor) == "string" then cursor else nil})
        end
        return id, runs
    end)
end

local function replay(ctx: sqlite.Context, path: string)
    sqlite.with_open(ctx, path, function(db)
        for _, row in db:query([[
            SELECT runs.ordinal, events.position, events.item_id, events.kind, events.text
            FROM events JOIN runs ON runs.id = events.run_id
            ORDER BY runs.ordinal, events.position
        ]]).rows do
            print(json.encode(row))
        end
    end)
end

local function runStatus(request: Request, threadId: string, runId: string): string
    local page = request("thread/turns/list", {threadId = threadId, itemsView = "notLoaded", limit = 10})
    for _, turn in page.data :: {{id: string, status: string}} do
        if turn.id == runId then
            return turn.status
        end
    end
    error("saved turn is missing from Codex")
end

local function seed(ctx: Context, client: Client, path: string, cwd: string, mode: string, marker: string?)
    sqlite.with_open(ctx, path, initialize)
    local request = client.request
    local thread = object(request("thread/start", {
        cwd = cwd, sandbox = "read-only", approvalPolicy = "never", historyMode = "paginated",
    }).thread)
    local threadId = thread.id :: string
    local live = mode == "arm-crash"
    local prompt = if live then [[Call the shell tool exactly once with this command in the current directory:
        i=0; while [ ! -f allow-finish ] && [ "$i" -lt 45 ]; do sleep 1; i=$((i + 1)); done; test -f allow-finish && printf gate-open
        When it succeeds and prints gate-open, reply only FINO-RECOVERED.]]
        else "Remember this marker for my next message: " .. assert(marker, "expected a fixture marker")
            .. ". Reply only READY. Do not call any tools."
    local runId = client.start_turn(threadId, prompt)
    if live then
        client.wait_gate(runId)
        assert(runStatus(request, threadId, runId) == "inProgress", "gate turn has already settled")
    else
        client.wait_turn(threadId, runId)
    end
    sqlite.with_open(ctx, path, function(db)
        db:transaction(function(tx)
            tx:execute("INSERT INTO session VALUES (1, ?)", {threadId})
            tx:execute("INSERT INTO runs VALUES (?, 1, NULL)", {runId})
        end)
    end)
    local run: Run = {id = runId}
    assert(journalPage(ctx, path, request, threadId, run, 1) == 1)
    if live then
        ctx.io["write-line"](table.concat({"armed", threadId, run.id, assert(run.cursor)}, "\t"))
        client.wait_turn(threadId, run.id)
        error("fixture expected Fino to be killed while the turn was active")
    end
    print("seed", threadId, run.id, run.cursor)
end

local function resume(ctx: Context, client: Client, path: string, cwd: string, mode: string)
    local threadId, runs = loadState(ctx, path)
    local request = client.request
    local thread = object(request("thread/resume", {
        threadId = threadId, excludeTurns = true, cwd = cwd,
        sandbox = "read-only", approvalPolicy = "never",
    }).thread)
    assert(thread.id == threadId, "Codex resumed a different thread")
    for _, run in runs do
        if mode == "audit" then
            local source: Run = {id = run.id}
            while true do
                local entries = itemPage(request, threadId, source, 16)
                if #entries == 0 then
                    break
                end
                for _, entry in entries do
                    print(json.encode(entry))
                end
                source.cursor = entries[#entries].item.id
            end
            continue
        end
        if mode == "recover" then
            local status = runStatus(request, threadId, run.id)
            ctx.io["write-line"](table.concat({"reconnected", threadId, run.id, status, assert(run.cursor)}, "\t"))
            if status == "inProgress" then
                client.wait_turn(threadId, run.id)
            else
                assert(status == "completed", "Codex turn did not survive: " .. status)
            end
        end
        local before = run.cursor
        local added = catchUp(ctx, path, request, threadId, run)
        print("catch-up", threadId, run.id, before, added, run.cursor)
    end
    if mode == "follow-up" then
        assert(#runs == 1, "the fixture already ran the follow-up")
        local runId = client.start_turn(threadId,
            "Reply with only the marker from my previous message. Do not call any tools.")
        assert(runId ~= runs[1].id, "Codex reused the run ID")
        client.wait_turn(threadId, runId)
        sqlite.with_open(ctx, path, function(db)
            db:execute("INSERT INTO runs VALUES (?, 2, NULL)", {runId})
        end)
        local run: Run = {id = runId}
        local added = catchUp(ctx, path, request, threadId, run)
        assert(added > 0, "follow-up had no replayable items")
        print("follow-up", threadId, runId, added, run.cursor)
    end
end

local function main(ctx: Context, args: {string})
    local mode, path = args[1], assert(args[2], "expected a journal database path")
    if mode == "replay" then
        replay(ctx, path)
        return
    end
    local live = mode == "arm-crash" or mode == "recover" or mode == "audit"
    assert(live or mode == "seed" or mode == "catch-up" or mode == "follow-up", "invalid journal mode")
    local cwd, endpoint = assert(args[3], "expected a scratch directory"), assert(args[4], "expected Codex endpoint")
    task.with_timeout(ctx, 90, function()
        task.scope(ctx, function(scope)
            if live then
                local socket = http.websocket(ctx, scope, endpoint)
                local client = connect(function(data) socket.send(data) end, function()
                    local frame = assert(socket.receive(), "Codex closed WebSocket")
                    assert(frame.type == "text", "expected a Codex text frame")
                    return frame.data
                end)
                if mode == "arm-crash" then
                    seed(ctx, client, path, cwd, mode)
                else
                    resume(ctx, client, path, cwd, mode)
                end
                socket.close()
            else
                local child = process.spawn(ctx, scope, {
                    endpoint, "app-server", "--disable", "plugins", "--disable", "shell_tool",
                    "--disable", "multi_agent", "-c", 'web_search="disabled"', "-c", "mcp_servers={}",
                }, {cwd = cwd})
                scope.spawn(function()
                    while child.read_stderr() do end
                end)
                local client = connect(stdio(child))
                if mode == "seed" then
                    seed(ctx, client, path, cwd, mode, args[5])
                else
                    resume(ctx, client, path, cwd, mode)
                end
                child.close_stdin()
                assert(child.wait().success, "Codex app-server failed")
            end
        end)
    end)
end

return {main = main}
