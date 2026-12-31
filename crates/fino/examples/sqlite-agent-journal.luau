--!strict
local agent = require("./agent-runner/agent")
local json = require("@fino/json")
local sqlite = require("@fino/sqlite")

local SESSION = "fixture-session"
local RUN = "fixture-run"
local INSERT_EVENT = "INSERT INTO events (run_id, sequence, payload) VALUES (?, ?, ?)"

-- A synthetic source with stable run IDs and cursors across processes.
local source: {agent.Event} = {
    {run_id = RUN, sequence = 1, kind = "started"},
    {run_id = RUN, sequence = 2, kind = "text", delta = "planning"},
    {run_id = RUN, sequence = 3, kind = "text", delta = "resumed"},
    {run_id = RUN, sequence = 4, kind = "finished", outcome = {state = "succeeded", text = "done"}},
}

local function readEvents(runId: string, after: number): agent.EventPage
    assert(runId == RUN and after >= 0 and after <= #source)
    local events: {agent.Event} = {}
    local cursor = math.min(after + 2, #source)
    for index = after + 1, cursor do
        table.insert(events, source[index])
    end
    return {events = events, cursor = cursor}
end

local function initialize(db: sqlite.Statements)
    db:execute("CREATE TABLE sessions (id TEXT PRIMARY KEY, provider TEXT NOT NULL)")
    db:execute([[
        CREATE TABLE runs (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            cursor INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL DEFAULT 'running'
        )
    ]])
    db:execute([[
        CREATE TABLE events (
            run_id TEXT NOT NULL,
            sequence INTEGER NOT NULL,
            payload TEXT NOT NULL,
            PRIMARY KEY (run_id, sequence)
        )
    ]])
    db:execute("INSERT INTO sessions VALUES (?, ?)", {SESSION, "fixture"})
    db:execute("INSERT INTO runs (id, session_id) VALUES (?, ?)", {RUN, SESSION})
end

local function checkpoint(db: sqlite.Statements): (number, string)
    local row = assert(db:query(
        "SELECT cursor, state FROM runs WHERE id = ? AND session_id = ?",
        {RUN, SESSION}
    ).rows[1])
    local cursor, state = row[1], row[2]
    assert(type(cursor) == "number" and type(state) == "string")
    return cursor, state
end

local function appendPage(db: sqlite.Connection, cursor: number, page: agent.EventPage, fail: boolean)
    local rows: {sqlite.Parameters} = {}
    local state: string = "running"
    for _, event in page.events do
        table.insert(rows, {event.run_id, event.sequence, json.encode(event)})
        if event.kind == "finished" then
            state = event.outcome.state
        end
    end
    if fail then
        -- The first INSERT succeeds. The second conflicts with the already saved event.
        rows[2][2] = cursor
    end
    db:transaction(function(tx: sqlite.Transaction)
        assert(tx:execute([[
            UPDATE runs SET cursor = ?, state = ?
            WHERE id = ? AND cursor = ? AND state = 'running'
        ]], {page.cursor, state, RUN, cursor}) == 1, "journal moved")
        assert(tx:execute_many(INSERT_EVENT, rows) == #rows)
    end)
end

local function replay(db: sqlite.Connection, cursor: number, state: string)
    print("cursor " .. cursor .. " " .. state)
    for _, row in db:query(
        "SELECT sequence, payload FROM events WHERE run_id = ? ORDER BY sequence", {RUN}
    ).rows do
        local sequence, payload = row[1], row[2]
        assert(type(sequence) == "number" and type(payload) == "string")
        local event = json.decode(payload) :: agent.Event
        assert(event.run_id == RUN and event.sequence == sequence)
        local suffix = if event.kind == "text" then " " .. event.delta
            elseif event.kind == "finished" then " " .. event.outcome.state else ""
        print(sequence .. " " .. event.kind .. suffix)
    end
end

local function main(ctx: sqlite.Context, args: {string})
    local mode, path = args[1], assert(args[2], "expected a journal database path")
    assert(mode == "seed" or mode == "fail" or mode == "resume" or mode == "replay", "invalid journal mode")
    sqlite.with_open(ctx, path, function(db: sqlite.Connection)
        if mode == "seed" then
            db:transaction(initialize)
        end
        local cursor, state = checkpoint(db)
        if mode == "replay" then
            replay(db, cursor, state)
            return
        end
        local page = readEvents(RUN, cursor)
        if #page.events == 0 then
            print("no new events after cursor " .. cursor)
            return
        end
        appendPage(db, cursor, page, mode == "fail")
        print("saved cursor " .. page.cursor .. " from " .. cursor)
    end)
end

return {main = main}
