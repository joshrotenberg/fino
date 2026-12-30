--!strict
local http = require("@fino/http")
local parser = require("@fino/sse-parser")
local task = require("@fino/task-types")
local check = require("@fino/context-check").check

export type Event = parser.Event
export type Stream = {
    read next: () -> Event?,
    read close: () -> (),
    read last_event_id: () -> string,
    read retry: () -> number?,
}

local function requestOptions(options: http.RequestOptions?): http.RequestOptions
    local defaults: http.RequestOptions = {}
    local request = table.clone(options or defaults)
    local headers: http.Headers = table.clone(request.headers or {})
    request.headers = headers
    for _, header in headers do
        if string.lower(header.name) == "accept" then
            return request
        end
    end
    table.insert(headers, {name = "accept", value = "text/event-stream"})
    return request
end

local function normalized(value: string): string
    return string.lower(string.match(value, "^%s*(.-)%s*$") or "")
end

local function headerProblem(headers: http.Headers): string?
    local hasContentType = false
    local invalidType = "SSE response requires one Content-Type of text/event-stream"
    for _, header in headers do
        local name = string.lower(header.name)
        if name == "content-type" then
            local essence = string.match(header.value, "^[^;]*") or ""
            if hasContentType or normalized(essence) ~= "text/event-stream" then
                return invalidType
            end
            hasContentType = true
        elseif name == "content-encoding" and normalized(header.value) ~= "identity" then
            return "SSE response requires identity Content-Encoding"
        end
    end
    return if hasContentType then nil else invalidType
end

local function open(ctx: http.Context, scope: task.Scope, url: string, options: http.RequestOptions?): Stream
    check(ctx, "http", "sse.open", true)
    local response = http.request(ctx, scope, url, requestOptions(options))
    if response.status ~= 200 and response.status ~= 204 then
        response.close()
        error("SSE request returned HTTP " .. tostring(response.status), 2)
    end
    local problem = if response.status == 200 then headerProblem(response.headers) else nil
    if problem ~= nil then
        response.close()
        error(problem, 2)
    end
    local decoder = parser.new()
    local closed = false
    local reader: thread? = nil

    local function close()
        scope.resource_owner()
        if not closed then
            closed = true
            decoder:discard()
            response.close()
        end
    end

    if response.status == 204 then
        close()
    end

    local function readNext(): Event?
        while not closed do
            local event = decoder:next()
            if event ~= nil then
                return event
            end
            local chunk = response.read()
            if closed or chunk == nil then
                close()
                return nil
            end
            decoder:push(chunk)
            scope.wait(0)
        end
        return nil
    end

    return table.freeze({
        next = function(): Event?
            scope.resource_owner()
            local active = reader
            assert(active == nil or coroutine.status(active) == "dead", "SSE stream already has a pending read")
            reader = coroutine.running()
            local ok, result = pcall(readNext)
            reader = nil
            if not ok then
                pcall(close)
                error(result, 0)
            end
            return result
        end,
        close = close,
        last_event_id = function(): string return decoder:last_event_id() end,
        retry = function(): number? return decoder:retry() end,
        -- Not in the type, so the checker reports it too.
        retry_ms = function() error("retry_ms was replaced by retry, in seconds", 2) end,
    })
end

return table.freeze({open = open})
