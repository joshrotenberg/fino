--!strict
local json = require("@fino/json")
local sqlite = require("@fino/sqlite")

type Object = {[string]: unknown}
type Cursor = string | {type: "item", itemId: string}
export type Request = (method: string, params: Object) -> Object
export type ItemEntry = {turnId: string, item: {id: string, type: string, text: string?}}
export type Run = {id: string, cursor: string?}

-- Keep the recovery page small so the live smoke exercises continuation.
local RECOVERY_PAGE_SIZE = 2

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

local function itemPage(
    request: Request, threadId: string, runId: string, cursor: Cursor?, limit: number
): ({ItemEntry}, string?)
    local result = request("thread/items/list", {
        threadId = threadId, turnId = runId, sortDirection = "asc", cursor = cursor, limit = limit,
    })
    local items = result.data :: {ItemEntry}
    assert(#items <= limit, "Codex exceeded the requested item limit")
    local nextCursor = result.nextCursor
    if nextCursor == nil or nextCursor == json.null then
        return items, nil
    end
    assert(type(nextCursor) == "string" and #nextCursor > 0 and nextCursor ~= cursor, "invalid item continuation")
    return items, nextCursor
end

local function appendPage(ctx: sqlite.Context, path: string, run: Run, items: {ItemEntry})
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
end

local function checkpointFirst(ctx: sqlite.Context, path: string, request: Request, threadId: string, run: Run)
    local items = itemPage(request, threadId, run.id, nil, 1)
    assert(#items == 1, "Codex did not return the first persisted item")
    appendPage(ctx, path, run, items)
end

local function catchUp(ctx: sqlite.Context, path: string, request: Request, threadId: string, run: Run): number
    local cursor: Cursor? = if run.cursor then {type = "item", itemId = run.cursor} else nil
    local total = 0
    repeat
        local items, nextCursor = itemPage(request, threadId, run.id, cursor, RECOVERY_PAGE_SIZE)
        if #items > 0 then
            appendPage(ctx, path, run, items)
            total += #items
        end
        cursor = nextCursor
    until cursor == nil
    return total
end

local function audit(request: Request, threadId: string, runId: string, visit: (ItemEntry) -> ())
    -- Start from the beginning and use only Codex's continuations. The audit
    -- never reads the journal or shares its item-anchor traversal.
    local cursor: string? = nil
    while true do
        local response = request("thread/items/list", {
            threadId = threadId, turnId = runId, sortDirection = "asc", cursor = cursor, limit = 1,
        })
        for _, entry in response.data :: {ItemEntry} do
            visit(entry)
        end
        local nextCursor = response.nextCursor
        if nextCursor == nil or nextCursor == json.null then
            return
        end
        assert(type(nextCursor) == "string" and #nextCursor > 0 and nextCursor ~= cursor, "invalid audit continuation")
        cursor = nextCursor
    end
end

return {initialize = initialize, checkpoint_first = checkpointFirst, catch_up = catchUp, audit = audit}
