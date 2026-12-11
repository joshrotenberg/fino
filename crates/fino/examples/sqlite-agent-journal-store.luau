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

type Page = {token: string?, size: number}

type Access = <R...>((sqlite.Connection) -> (R...)) -> (R...)

local function fileAccess(ctx: sqlite.Context, path: string): Access
    return function<R...>(use: (sqlite.Connection) -> (R...)): (R...)
        return sqlite.with_open(ctx, path, use)
    end
end

-- A side table keeps the original journal schema readable. An absent row on an
-- existing run denotes a journal created before continuations were recorded.
local function pageState(access: Access, run: Run): Page?
    return access(function(db): Page?
        db:execute([[CREATE TABLE IF NOT EXISTS page_checkpoints (
            run_id TEXT PRIMARY KEY, token TEXT, page_size INTEGER NOT NULL
        )]])
        local row = assert(db:query([[
            SELECT runs.cursor, p.token, p.page_size FROM runs
            LEFT JOIN page_checkpoints p ON p.run_id = runs.id WHERE runs.id = ?
        ]], {run.id}).rows[1], "missing journal run")
        local anchor, token, size = row[1], row[2], row[3]
        assert((if type(anchor) == "string" then anchor else nil) == run.cursor, "journal moved")
        if type(size) ~= "number" then return nil end
        return {token = if type(token) == "string" then token else nil, size = size}
    end)
end

local function appendPage(access: Access, run: Run, items: {ItemEntry},
    previousToken: string?, nextToken: string?, size: number)
    local nextCursor = if #items > 0 then items[#items].item.id else run.cursor
    access(function(db)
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
                    AND (SELECT token FROM page_checkpoints WHERE run_id = runs.id) IS ?
            ]], {nextCursor or sqlite.null, run.id, run.cursor or sqlite.null, previousToken or sqlite.null}) == 1,
                "journal moved")
            tx:execute([[INSERT INTO page_checkpoints (run_id, token, page_size) VALUES (?, ?, ?)
                ON CONFLICT(run_id) DO UPDATE SET token = excluded.token, page_size = excluded.page_size
            ]], {run.id, nextToken or sqlite.null, size})
            assert(tx:execute_many("INSERT INTO events VALUES (?, ?, ?, ?, ?, ?)", rows) == #rows)
        end)
    end)
    run.cursor = nextCursor
end

local function checkpointFirst(access: Access, request: Request, threadId: string, run: Run)
    assert(not pageState(access, run) and not run.cursor, "run is already checkpointed")
    local items, nextToken = itemPage(request, threadId, run.id, nil, 1)
    assert(#items == 1, "Codex did not return the first persisted item")
    appendPage(access, run, items, nil, nextToken, 1)
end

-- Old checkpoints have only an item ID. Reconstruct the continuation from the
-- provider's ordered history before importing anything beyond the stored prefix.
local function recoverLegacyPage(access: Access, request: Request,
    threadId: string, run: Run): Page
    local stored = access(function(db)
        return db:query("SELECT item_id FROM events WHERE run_id = ? ORDER BY position", {run.id}).rows
    end)
    assert(#stored > 0 and stored[#stored][1] == run.cursor, "journal checkpoint disagrees with its events")
    local cursor: string? = nil
    local position = 1
    repeat
        local items, nextToken = itemPage(request, threadId, run.id, cursor, 1)
        if #items > 0 then
            assert(items[1].turnId == run.id and items[1].item.id == stored[position][1],
                "journal prefix disagrees with provider history")
            position += 1
        end
        cursor = nextToken
        if position > #stored then
            appendPage(access, run, {}, nil, cursor, 1)
            return {token = cursor, size = 1}
        end
    until not cursor
    error("provider history ended before the journal checkpoint")
end

local function catchUp(access: Access, request: Request, threadId: string, run: Run): number
    local state = pageState(access, run)
    if not state and run.cursor then
        state = recoverLegacyPage(access, request, threadId, run)
    end
    local token = if state then state.token else nil
    local size = if state and token then state.size else RECOVERY_PAGE_SIZE
    local cursor: Cursor? = token or (if run.cursor then {type = "item", itemId = run.cursor} else nil)
    local total = 0
    repeat
        local items, nextToken = itemPage(request, threadId, run.id, cursor, size)
        if #items > 0 or token ~= nextToken then
            appendPage(access, run, items, token, nextToken, size)
            total += #items
        end
        cursor = nextToken
        token = nextToken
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

local function checkpointFile(ctx: sqlite.Context, path: string, request: Request, threadId: string, run: Run)
    checkpointFirst(fileAccess(ctx, path), request, threadId, run)
end

local function catchUpFile(ctx: sqlite.Context, path: string, request: Request, threadId: string, run: Run): number
    return catchUp(fileAccess(ctx, path), request, threadId, run)
end

return {
    initialize = initialize, audit = audit, checkpoint_first = checkpointFile, catch_up = catchUpFile,
    checkpoint_first_with = checkpointFirst, catch_up_with = catchUp,
}
