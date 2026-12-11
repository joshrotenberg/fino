--!strict
local journal = require("./sqlite-agent-journal-store")
local json = require("@fino/json")
local sqlite = require("@fino/sqlite")

local THREAD = "thread"
local RUN = "turn"

local function item(id: string, kind: string): journal.ItemEntry
    return {turnId = RUN, item = {id = id, type = kind, text = "payload for " .. id}}
end

local user = item("user", "userMessage")
local command = item("command", "commandExecution")
local reasoning = item("reasoning", "reasoning")
local reply = item("reply", "agentMessage")

local function main(ctx: sqlite.Context, args: {string})
    local path = assert(args[1], "expected a database path")
    local mode = args[2] or "all"
    local liveSeed = args[3] == "active"
    local seeding = false
    local auditing = false
    local request: journal.Request = function(method, params)
        assert(method == "thread/items/list" and params.threadId == THREAD and params.turnId == RUN)
        assert(params.sortDirection == "asc")
        local cursor = params.cursor
        if cursor == nil then
            assert(params.limit == 1)
            return {data = {user}, nextCursor = if seeding and liveSeed then json.null else "after-user"}
        elseif type(cursor) == "table" then
            local anchor = cursor :: {type: string, itemId: string}
            assert(params.limit == 2 and anchor.type == "item")
            if liveSeed and anchor.itemId == user.item.id then
                return {data = {command}, nextCursor = "after-command-2"}
            elseif anchor.itemId == reply.item.id then
                return {data = {}, nextCursor = json.null}
            end
            -- A replacement anchor does not enumerate this continuation's items.
            return {data = {reply}, nextCursor = json.null}
        elseif cursor == "after-user" then
            assert(params.limit == 1)
            return {data = {command}, nextCursor = "after-command-1"}
        elseif cursor == "after-command-1" or cursor == "after-command-2" then
            assert(cursor == "after-command-" .. tostring(params.limit), "changed continuation page size")
            assert(auditing or mode ~= "resume", "repeated an already checkpointed empty page")
            assert(mode ~= "interrupt", "injected interruption after command checkpoint")
            return {data = {}, nextCursor = "remaining-" .. tostring(params.limit)}
        elseif cursor == "remaining-1" or cursor == "remaining-2" then
            assert(cursor == "remaining-" .. tostring(params.limit), "changed continuation page size")
            assert(mode ~= "interrupt-empty", "injected interruption after empty checkpoint")
            if params.limit == 2 then
                return {data = {reasoning, reply}, nextCursor = json.null}
            end
            return {data = {reasoning}, nextCursor = "last-item"}
        end
        assert(cursor == "last-item" and params.limit == 1)
        return {data = {reply}, nextCursor = json.null}
    end

    if mode == "seed" or mode == "all" or mode == "legacy" then
        sqlite.with_open(ctx, path, function(db)
            journal.initialize(db)
            db:execute("INSERT INTO runs VALUES (?, 1, NULL)", {RUN})
        end)
        seeding = true
        local seed: journal.Run = {id = RUN}
        sqlite.with_open(ctx, path, function(db) return journal.checkpoint_first(db, request, THREAD, seed) end)
        seeding = false
        assert(seed.cursor == user.item.id)
        if mode == "legacy" then
            sqlite.with_open(ctx, path, function(db) db:execute("DROP TABLE page_checkpoints") end)
        end
        if mode ~= "all" then return end
    end

    local run: journal.Run = {id = RUN}
    sqlite.with_open(ctx, path, function(db)
        local cursor = db:query("SELECT cursor FROM runs WHERE id = ?", {RUN}).rows[1][1]
        assert(type(cursor) == "string")
        run.cursor = cursor
    end)
    local before = run.cursor
    local added = sqlite.with_open(ctx, path, function(db) return journal.catch_up(db, request, THREAD, run) end)
    assert(run.cursor == reply.item.id)
    if mode == "resume" then
        assert(before == command.item.id and added == 2)
    elseif mode == "retry" then
        assert(before == reply.item.id and added == 0)
    else
        assert(mode == "all" and added == 3)
    end

    local audited: {journal.ItemEntry} = {}
    auditing = true
    journal.audit(request, THREAD, RUN, function(entry) table.insert(audited, entry) end)
    sqlite.with_open(ctx, path, function(db)
        local stored = db:query("SELECT position, run_id, item_id, kind, payload FROM events ORDER BY position").rows
        assert(#stored == 4 and #stored == #audited)
        for position, entry in audited do
            local row = stored[position]
            assert(row[1] == position and row[2] == entry.turnId and row[3] == entry.item.id)
            assert(row[4] == entry.item.type and row[5] == json.encode(entry.item))
        end
    end)
end

return {main = main}
