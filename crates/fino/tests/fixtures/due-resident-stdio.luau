--!strict
-- fino: script
local host = require("@fino/host")
local json = require("@fino/json")

type Object = {[string]: unknown}
local ctx, argv = host.arguments(...)
local scenario = assert(string.match(argv[3] or "", "([^/\\]+)$"), "expected a named fixture workspace")
local provider = if string.match(scenario, "^codex") then "codex" else "claude"
local raced = string.match(scenario, "%-raced$") ~= nil
local stage = "discover"
local session = "resident-reference"
local firstRun = "run-one"
local nextRun = "run-two"

local function snapshot(run: string, status: string?, text: string?): Object
    return {run = run, session = session, provider = provider, state = if status then "finished" else "running",
        result = if status then {status = status, text = text or ""} else json.null}
end

local function item(cursor: number, run: string, kind: string, data: Object?): Object
    return {session = session, run = run, cursor = cursor, kind = kind, data = data or {}}
end

local function textItem(cursor: number, run: string, text: string, parent: string?): Object
    if provider == "codex" then
        return item(cursor, run, "native", {provider = "codex",
            method = if parent then "item/reasoning/textDelta" else "item/agentMessage/delta",
            params = {threadId = "native-thread", turnId = "native-turn", itemId = "item", delta = text}})
    end
    return item(cursor, run, "native", {provider = "claude", event = {type = "stream_event",
        parent_tool_use_id = parent, event = {type = "content_block_delta", delta = {type = "text_delta", text = text}}}})
end

local function page(items: {Object}, cursor: number, latest: number?): Object
    return {items = items, cursor = cursor, latest_cursor = latest or cursor, closed = false}
end

local function call(name: unknown, args: Object): Object
    if name == "session_list" then
        assert(stage == "discover" and args.here == true and args.n == 3 and args.prompt_chars == 1)
        stage = "spawn"
        return {outcome = "ok", sessions = {{session_id = "native-history-id", provider = "claude", state = "at-rest"}}}
    elseif name == "spawn" then
        assert(stage == "spawn" and args.access == "read" and args.timeout_ms == 20000)
        assert(args.provider == provider, "unexpected Due backend")
        assert(args.prompt == "Write a long numbered list of kinds of trees, one per line.")
        stage = "live"
        return snapshot(firstRun)
    elseif name == "inspect" then
        if stage == "live" then
            assert(args.run == firstRun)
            return snapshot(firstRun)
        elseif stage == "interrupted" then
            assert(args.run == firstRun)
            return snapshot(firstRun, "cancelled")
        end
        assert((stage == "followed" or stage == "follow-page-two") and args.run == nextRun)
        return snapshot(nextRun, "succeeded", "fino-due-follow-up")
    elseif name == "read_items" then
        assert(args.session == session)
        if stage == "live" then
            assert(args.after == 0)
            stage = "live-read"
            return page({item(1, firstRun, "run_admitted"), textItem(2, "another-run", "wrong run"),
                textItem(3, firstRun, "nested text", "tool-call"), textItem(4, firstRun, ""),
                textItem(5, firstRun, "oak")}, 5)
        elseif stage == "interrupted" then
            assert(args.after == 5)
            stage = "settled"
            return page({item(6, firstRun, "run_finished")}, 6)
        elseif stage == "followed" then
            assert(args.after == 6)
            stage = "follow-page-two"
            return page({item(7, nextRun, "run_admitted"), textItem(8, nextRun, "fino-due-")}, 8, 11)
        end
        assert(stage == "follow-page-two" and args.after == 8)
        stage = "follow-settled"
        return page({textItem(9, firstRun, "previous run"), textItem(10, nextRun, "follow-up"),
            item(11, nextRun, "run_finished")}, 11)
    elseif name == "interrupt" then
        assert(stage == "live-read" and args.run == firstRun)
        if raced then
            stage = "raced"
            return snapshot(firstRun, "succeeded", "completed before interrupt")
        end
        stage = "interrupted"
        return snapshot(firstRun, "cancelled")
    elseif name == "follow_up" then
        assert(stage == "settled" and args.session == session and args.timeout_ms == 20000)
        assert(args.prompt == "Reply with just: fino-due-follow-up")
        stage = "followed"
        return snapshot(nextRun)
    elseif name == "release_session" then
        assert(stage == "follow-settled" and args.session == session)
        stage = "released"
        return {released = true}
    end
    error("unexpected method: " .. tostring(name))
end

while true do
    local line = ctx.io["read-line"]()
    if line == nil then break end
    local request = json.decode(line) :: Object
    if request.id == nil then continue end
    local parameters = request.params :: Object
    local result: Object
    if request.method == "initialize" then
        result = {protocolVersion = parameters.protocolVersion, capabilities = {tools = {}},
            serverInfo = {name = "due-resident-fixture", version = "0.1.0"}}
    else
        assert(request.method == "tools/call")
        result = {content = json.array(), structuredContent = call(parameters.name, parameters.arguments :: Object)}
    end
    ctx.io["write-line"](json.encode({jsonrpc = "2.0", id = request.id, result = result}))
end
assert(stage == (if raced then "raced" else "released"), "connection closed before the expected final request")
