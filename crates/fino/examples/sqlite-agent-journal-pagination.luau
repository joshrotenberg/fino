--!strict
local journal = require("./sqlite-agent-journal-store")
local json = require("@fino/json")
local sqlite = require("@fino/sqlite")

local THREAD = "thread"
local RUN = "turn"

local function item(id: string, kind: string): journal.ItemEntry
    return {turnId = RUN, item = {id = id, type = kind}}
end

local user = item("user", "userMessage")
local command = item("command", "commandExecution")
local reasoning = item("reasoning", "reasoning")
local reply = item("reply", "agentMessage")

local request: journal.Request = function(method, params)
    assert(method == "thread/items/list" and params.threadId == THREAD and params.turnId == RUN)
    assert(params.sortDirection == "asc")
    local cursor = params.cursor
    if cursor == nil then
        assert(params.limit == 1)
        return {data = {user}, nextCursor = "audit-command"}
    elseif type(cursor) == "table" then
        local anchor = cursor :: {type: string, itemId: string}
        assert(params.limit == 2 and anchor.type == "item")
        if anchor.itemId == user.item.id then
            return {data = {command}, nextCursor = "recover-rest"}
        elseif anchor.itemId == command.item.id then
            -- A new item-anchor request bypasses an item scoped to the continuation.
            return {data = {reply}, nextCursor = json.null}
        end
        assert(anchor.itemId == reply.item.id)
        return {data = {}, nextCursor = json.null}
    end

    if cursor == "recover-rest" then
        assert(params.limit == 2)
        return {data = {reasoning, reply}, nextCursor = json.null}
    end
    assert(params.limit == 1)
    if cursor == "audit-command" then
        return {data = {command}, nextCursor = "audit-reasoning"}
    elseif cursor == "audit-reasoning" then
        return {data = {reasoning}, nextCursor = "audit-reply"}
    end
    assert(cursor == "audit-reply")
    return {data = {reply}, nextCursor = json.null}
end

local function main(ctx: sqlite.Context, args: {string})
    local path = assert(args[1], "expected a database path")
    sqlite.with_open(ctx, path, function(db)
        journal.initialize(db)
        db:execute("INSERT INTO runs VALUES (?, 1, NULL)", {RUN})
    end)

    local seed: journal.Run = {id = RUN}
    journal.checkpoint_first(ctx, path, request, THREAD, seed)
    assert(seed.cursor == user.item.id)
    local recovered = {id = RUN, cursor = seed.cursor}
    assert(journal.catch_up(ctx, path, request, THREAD, recovered) == 3)
    assert(recovered.cursor == reply.item.id)
    assert(journal.catch_up(ctx, path, request, THREAD, recovered) == 0)

    local audited: {string} = {}
    journal.audit(request, THREAD, RUN, function(entry)
        table.insert(audited, entry.item.id)
    end)
    assert(table.concat(audited, ",") == "user,command,reasoning,reply")
    sqlite.with_open(ctx, path, function(db)
        local stored = db:query("SELECT item_id FROM events ORDER BY position").rows
        assert(#stored == #audited)
        for position, id in audited do
            assert(stored[position][1] == id)
        end
    end)
end

return {main = main}
