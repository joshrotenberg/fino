--!strict
-- fino: script

local access = require("./access")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")

type Provider = "claude" | "codex"
type Request = access.Access & {provider: Provider, prompt: string, timeout: number, cwd: string?, executable: string}
type Object = {[string]: unknown}
type Stream = {text: string, started: boolean, completed: boolean, failed: boolean, reportedError: boolean}
type Result = {provider: unknown, status: "ok" | "timeout" | "error", text: string, exit_code: unknown, error: unknown}

local MAX_RECORD = 1024 * 1024
local MAX_STDOUT = 8 * MAX_RECORD

local function object(value: unknown): Object?
    if type(value) == "table" and not json.is_array(value) then
        return value :: Object
    end
    return nil
end

local function pathField(value: unknown, message: string): string?
    if value == nil then
        return nil
    end
    assert(type(value) == "string" and #value > 0 and not value:find("\0", 1, true), message)
    return value
end

local FIELDS = {
    provider = true, prompt = true, cwd = true, executable = true, timeout = true,
    access = true, network = true, directories = true, keep_env = true, settings = true,
}

-- An absent field is false or an empty list. null is an error, like any other type.
local function flag(value: unknown): boolean
    assert(value == nil or type(value) == "boolean", "expected true or false")
    return value == true
end

local function strings(value: unknown, message: string): {string}
    local result: {string} = {}
    if value ~= nil then
        assert(type(value) == "table" and json.is_array(value), message)
        for _, item in value :: {unknown} do
            local text = assert(pathField(item, message), message)
            table.insert(result, text)
        end
    end
    return result
end

local function readRequest(ctx: host.Context, filename: string): Request?
    local request = assert(object(json.decode(fs.read_bounded(ctx, filename, MAX_RECORD))), "expected a JSON object")
    if request.timeout_ms ~= nil then
        return nil
    end
    for key in request do
        assert(FIELDS[key], "unknown request field")
    end
    local provider, prompt, timeout = request.provider, request.prompt, request.timeout
    assert(provider == "claude" or provider == "codex", "expected claude or codex")
    assert(type(prompt) == "string" and #prompt > 0, "expected a nonempty prompt")
    if timeout == nil then
        timeout = 60
    end
    assert(type(timeout) == "number" and timeout >= 0.001 and timeout <= 1800,
        "expected a timeout between 0.001 and 1800 seconds")
    local mode = if request.access == nil then "read" else request.access
    local settings = if request.settings == nil then "none" else request.settings
    assert(mode == "read" or mode == "write", "expected read or write")
    assert(settings == "none" or settings == "user" or settings == "project", "expected none, user or project")
    local keep = strings(request.keep_env, "invalid keep_env")
    for _, name in keep do
        assert(name:find("^[%a_][%w_]*$"), "invalid keep_env")
    end
    return {
        provider = provider, prompt = prompt, timeout = timeout,
        access = mode, network = flag(request.network), settings = settings, keep_env = keep,
        directories = strings(request.directories, "invalid directories"),
        cwd = pathField(request.cwd, "invalid cwd"),
        executable = pathField(request.executable, "invalid executable") or provider,
    }
end

local function readClaude(stream: Stream, event: Object): boolean
    if event.type == "system" and event.subtype == "init" then
        stream.started = true
    elseif event.type == "result" then
        if event.is_error == true or (type(event.subtype) == "string" and event.subtype ~= "success") then
            stream.failed = true
        elseif event.is_error == false and event.subtype == "success" and type(event.result) == "string" then
            stream.completed = true
            stream.text = event.result
        else
            return false
        end
    elseif event.type == "assistant" and not stream.completed and not stream.failed
        and (event.parent_tool_use_id == nil or event.parent_tool_use_id == json.null)
        and (event.error == nil or event.error == json.null) then
        local message = object(event.message)
        local content = if message then message.content else nil
        if type(content) ~= "table" or not json.is_array(content) then
            return false
        end
        local blocks: {string} = {}
        for _, value in content :: {unknown} do
            local block = object(value)
            if not block or type(block.type) ~= "string" then
                return false
            end
            if block.type == "text" then
                if type(block.text) ~= "string" then
                    return false
                end
                table.insert(blocks, block.text)
            end
        end
        if #blocks > 0 then
            stream.text = table.concat(blocks)
        end
    end
    return true
end

local function readCodex(stream: Stream, event: Object): boolean
    if event.type == "turn.started" then
        stream.started = true
    elseif event.type == "turn.completed" then
        stream.completed = true
    elseif event.type == "turn.failed" then
        stream.failed = true
    elseif event.type == "error" then
        -- Codex also emits this event while retrying. Wait for the turn outcome.
        stream.reportedError = true
    elseif event.type == "item.completed" and not stream.completed and not stream.failed then
        local item = object(event.item)
        if not item or type(item.type) ~= "string" then
            return false
        end
        if item.type == "agent_message" then
            if type(item.text) ~= "string" then
                return false
            end
            stream.text = item.text
        end
    end
    return true
end

local function readStdout(child: process.Child, scope: task.Scope, readEvent: (Object) -> boolean): string?
    local pending = ""
    local total = 0
    local invalid = false
    local function handle(line: string)
        if not invalid and line:find("%S") then
            local ok, value = pcall(json.decode, line)
            local event = if ok then object(value) else nil
            invalid = not event or type(event.type) ~= "string" or not readEvent(event)
        end
    end

    while true do
        local chunk = child.read_stdout()
        if not chunk then
            if pending ~= "" then
                handle(pending)
            end
            return if invalid then "invalid_stream" else nil
        end
        local bytes = #chunk
        local data = pending .. chunk:sub(1, MAX_STDOUT - total)
        total += bytes
        local offset = 1
        while true do
            local stop = data:find("\n", offset, true)
            if not stop then break end
            if stop - offset > MAX_RECORD then
                return "output_limit"
            end
            handle(data:sub(offset, stop - 1))
            offset = stop + 1
        end
        pending = data:sub(offset)
        if #pending > MAX_RECORD or total > MAX_STDOUT then
            return "output_limit"
        end
        scope.wait(0)
    end
end

local function run(ctx: host.Context, request: Request, launch: access.Launch): Result
    local readEvent = if request.provider == "claude" then readClaude else readCodex
    local stream: Stream = {text = "", started = false, completed = false, failed = false, reportedError = false}
    local result: Result = {provider = request.provider, status = "error", text = "", exit_code = json.null, error = json.null}
    local spawned = false
    local promptSent = false
    local outputError: string? = nil
    local exit: process.ExitStatus? = nil

    local ok, failure = pcall(task.with_timeout, ctx, request.timeout, function()
        task.scope(ctx, function(scope)
            local child = process.spawn(ctx, scope, launch.argv, {cwd = request.cwd, env = launch.env})
            spawned = true
            scope.spawn(function()
                promptSent = pcall(child.write, request.prompt)
                child.close_stdin()
            end)
            local stderrDone = false
            scope.spawn(function()
                while child.read_stderr() do
                    scope.wait(0)
                end
                stderrDone = true
            end)
            outputError = readStdout(child, scope, function(event)
                return readEvent(stream, event)
            end)
            if outputError == "output_limit" then
                scope.cancel()
                return
            end
            -- Keep scope ownership of the child until both output pipes reach EOF.
            while not stderrDone do
                scope.wait(0.005)
            end
            exit = child.wait()
        end)
        return true
    end)

    result.text = stream.text
    if exit and exit.signal == nil then
        result.exit_code = exit.status
    end
    if not ok then
        if tostring(failure):match("^[^\n]+") == "evaluation deadline exceeded" then
            result.status, result.error = "timeout", "deadline_exceeded"
        else
            result.error = if spawned then "process_io" else "spawn_failed"
        end
    elseif outputError then
        result.error = outputError
    elseif not stream.started and exit and not exit.success then
        result.error = "not_started"
    elseif stream.failed or (stream.reportedError and not stream.completed) then
        result.error = "provider_failed"
    elseif exit and not exit.success then
        result.error = "child_exit"
    elseif not promptSent then
        result.error = "prompt_incomplete"
    elseif not stream.completed then
        result.error = "missing_completion"
    else
        result.status = "ok"
    end
    return result
end

local ctx, argv = host.arguments(...)
local result: Result = {provider = json.null, status = "error", text = "", exit_code = json.null, error = "invalid_request"}
local launcherStatus = 2
if #argv == 1 then
    local ok, request = pcall(readRequest, ctx, argv[1])
    if ok then
        if request then
            local prepared, launch = pcall(access.prepare, ctx, request.provider, request.executable, request.cwd, request)
            if prepared and launch then
                result = run(ctx, request, launch)
                launcherStatus = if result.status == "ok" then 0 elseif result.status == "timeout" then 124 else 1
            elseif prepared then
                result.provider, result.error = request.provider, "unsupported_version"
            end
        else
            result.error = "obsolete_timeout_ms"
        end
    end
end
io.write_line(ctx, json.encode(result))
process.exit(ctx, launcherStatus)
