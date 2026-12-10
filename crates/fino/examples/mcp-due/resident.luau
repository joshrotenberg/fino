--!strict
local agent = require("@fino/agent")
local mcp = require("@fino/mcp")
local session_list = require("./session-list")
local view = require("./session-view")

type Object = {[string]: unknown}
export type Provider = "claude" | "codex"
export type Run = {
    read reference: agent.Run,
    read read_events: () -> {agent.Event},
    read interrupt: () -> agent.Interrupt,
}
export type Resident = {
    read first: Run,
    read follow_up: (agent.Turn) -> (Run?, "busy"?),
    read release: () -> agent.Release,
}

local function object(value: unknown, message: string): Object
    assert(type(value) == "table", message)
    return value :: Object
end

local function call(client: mcp.Client, tool: string, args: Object): Object
    local reply = client.call_tool(tool, args)
    local body = reply.structuredContent
    if reply.isError then
        local reason = if body then body.error else nil
        if type(reason) == "table" then
            local failure = reason :: Object
            local kind = tostring(failure.kind or "tool error")
            local message = failure.message
            error(if type(message) == "string" then `Due {tool} ({kind}): {message}` else `Due {tool} ({kind})`, 2)
        end
        error(`Due {tool} returned a tool error without details`, 2)
    end
    return assert(body, "Due " .. tool .. " returned no structured content")
end

local function discover(client: mcp.Client): {view.Session}
    local result = view.summarize(session_list.call(client, {here = true, n = 3, prompt_chars = 1}))
    assert(result.outcome == "ok", "Due session discovery failed: " .. result.outcome)
    return result.sessions
end

local function nativeText(item: Object, provider: Provider): string?
    local data = object(item.data, "invalid Due native item data")
    if data.provider ~= provider then return nil end
    if provider == "codex" then
        if data.method ~= "item/agentMessage/delta" then return nil end
        local params = object(data.params, "invalid Codex message delta")
        return if type(params.delta) == "string" then params.delta else nil
    end
    local native = object(data.event, "invalid Claude item")
    if native.type ~= "stream_event" or type(native.parent_tool_use_id) == "string" then return nil end
    local event = object(native.event, "invalid Claude stream event")
    if event.type ~= "content_block_delta" then return nil end
    local delta = object(event.delta, "invalid Claude content delta")
    return if delta.type == "text_delta" and type(delta.text) == "string" then delta.text else nil
end

local function outcome(snapshot: Object): agent.Outcome
    local result = object(snapshot.result, "finished Due run has no result")
    if result.status == "cancelled" then return {state = "cancelled"} end
    if result.status == "succeeded" then
        local message = result.text
        assert(type(message) == "string", "successful Due run has no text")
        return {state = "succeeded", text = message}
    end
    local failure = result.error
    local message = if type(failure) == "table" then (failure :: Object).message else nil
    return {state = "failed", message = if type(message) == "string" then message else tostring(result.status)}
end

local function spawn(client: mcp.Client, provider: Provider, turn: agent.Turn): Resident
    local started = call(client, "spawn", {provider = provider, access = "read", prompt = turn.prompt,
        timeout_ms = turn.timeout_ms})
    local session = started.session
    assert(type(session) == "string" and #session > 0, "Due spawn returned no session reference")
    local cursor = 0
    local active: string? = nil
    local released = false

    local function handle(snapshot: Object): Run
        local id = snapshot.run
        assert(type(id) == "string" and #id > 0 and snapshot.session == session and snapshot.provider == provider,
            "invalid Due run references or provider")
        active = id
        local sequence = 0
        local finished = false
        local interruptState: agent.Interrupt? = nil

        local function readEvents(): {agent.Event}
            if finished then return {} end
            -- Inspect first so a terminal snapshot cannot overtake unread journal items.
            local state = call(client, "inspect", {run = id})
            assert(state.run == id and state.session == session, "Due inspect returned a different run")
            local page = call(client, "read_items", {session = session, after = cursor})
            local nextCursor, latest = page.cursor, page.latest_cursor
            assert(type(nextCursor) == "number" and type(latest) == "number" and nextCursor >= cursor
                and latest >= nextCursor and type(page.items) == "table", "invalid Due journal page")
            local events: {agent.Event} = {}
            local nextSequence = sequence
            local itemCursor = cursor
            for _, value in page.items :: {unknown} do
                local item = object(value, "invalid Due journal item")
                assert(item.session == session and item.cursor == itemCursor + 1, "non-contiguous Due journal page")
                itemCursor += 1
                if item.run == id then
                    if item.kind == "run_admitted" then
                        nextSequence += 1
                        local event: agent.Event = {kind = "started", run_id = id, sequence = nextSequence}
                        table.insert(events, event)
                    elseif item.kind == "native" then
                        local text = nativeText(item, provider)
                        if text == nil or #text == 0 then continue end
                        nextSequence += 1
                        local event: agent.Event = {kind = "text", run_id = id, sequence = nextSequence, delta = text}
                        table.insert(events, event)
                    end
                end
            end
            assert(itemCursor == nextCursor, "Due journal page cursor does not match its items")
            if state.state == "finished" and nextCursor == latest then
                local terminal = outcome(state)
                local event: agent.Event = {kind = "finished", run_id = id, sequence = nextSequence + 1, outcome = terminal}
                table.insert(events, event)
                active = nil
                finished = true
            end
            cursor = nextCursor
            sequence = nextSequence
            return events
        end

        local function interrupt(): agent.Interrupt
            if finished then return "settled" end
            if interruptState then return interruptState end
            local reply = call(client, "interrupt", {run = id})
            assert(reply.run == id and reply.session == session and reply.state == "finished",
                "Due interrupt returned an invalid run snapshot")
            local status = if outcome(reply).state == "cancelled" then "requested" else "settled"
            interruptState = status
            return status
        end

        return {reference = {id = id, session_id = session}, read_events = readEvents, interrupt = interrupt}
    end

    local first = handle(started)
    local function followUp(nextTurn: agent.Turn): (Run?, "busy"?)
        assert(not released, "Due session already released")
        if active ~= nil then return nil, "busy" end
        local nextRun = call(client, "follow_up", {session = session, prompt = nextTurn.prompt,
            timeout_ms = nextTurn.timeout_ms})
        return handle(nextRun), nil
    end

    local function release(): agent.Release
        if released then return "unknown_session" end
        if active ~= nil then return "busy" end
        assert(call(client, "release_session", {session = session}).released == true, "Due did not release the session")
        released = true
        return "released"
    end

    return {first = first, follow_up = followUp, release = release}
end

return {discover = discover, spawn = spawn}
