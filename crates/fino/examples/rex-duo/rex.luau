--!strict
-- Sessions, splits and program status of Rex, through its `rex` command.
local host = require("@fino/host")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")

export type Start = {read command: {string}, read cwd: string?}
export type Split = {
    read command: {string},
    read cwd: string?,
    read beside: string?,
    read direction: ("right" | "below")?,
}
export type Event = {
    read block: string,
    read state: string,
    read kind: string?,
    read message: string?,
    read app: string?,
    read exit_code: number?,
}
export type Session = {
    read id: string,
    read first: string,
    read split: (options: Split) -> string,
    read wait: (seconds: number, accept: (Event) -> boolean) -> Event?,
    read capture: (block: string) -> string,
    read detach: () -> (),
    read close: () -> (),
}
-- `key` tells whether a report was seen before, and `text` whether it says the
-- same as another one.
type Report = {event: Event, key: string, text: string}

local COMMAND_LIMIT = 10 -- seconds for one `rex` command
local CHECK_EVERY = 2 -- seconds between two looks at the current status
local GRACE = 0.5 -- seconds for an event to show what a look found
local TICK = 0.02
local NOT_FOUND = 3 -- the exit status of `rex` for a session or block that is gone

local function run(ctx: host.Context, argv: {string}): (string?, number, string)
    local command = table.clone(argv)
    table.insert(command, 1, "rex")
    local result = process.run(ctx, command, {timeout = COMMAND_LIMIT})
    local output = string.gsub(result.stdout or "", "%s+$", "")
    local problem = string.gsub(result.stderr or "", "%s+$", "")
    return if result.success then output else nil, result.status, problem
end

local function rex(ctx: host.Context, argv: {string}): string
    local output, status, problem = run(ctx, argv)
    if output == nil then
        error(`rex {argv[1]} failed with status {status}: {problem}`, 0)
    end
    return output
end

local function start(argv: {string}, options: {read command: {string}, read cwd: string?}): {string}
    if options.cwd ~= nil then
        table.insert(argv, "--cwd")
        table.insert(argv, options.cwd)
    end
    table.insert(argv, "--")
    return table.move(options.command, 1, #options.command, #argv + 1, argv)
end

-- The report in a status record. A record with an id is that of a subtask.
local function reported(block: string, record: any): Report?
    if type(record) ~= "table" or (record.id or "") ~= "" or type(record.state) ~= "string" then
        return nil
    end
    local event: Event = {
        block = block, state = record.state, kind = record.kind, message = record.msg, app = record.app,
    }
    local text = `{record.state}|{record.kind}|{record.msg}|{record.app}`
    return {event = event, key = `{record.updated_at}|{text}`, text = text}
end

local function exited(block: string, code: number?): Report
    return {event = {block = block, state = "exited", exit_code = code}, key = "exited", text = "exited"}
end

-- One line of `rex events --json`, or nil for an event that is not used here.
local function parse(line: string): Report?
    local ok, outer = pcall(json.decode, line)
    local inner: any = if ok and type(outer) == "table" then (outer :: any).payload else nil
    inner = if type(inner) == "table" and type(inner.event) == "table" then inner.event.payload else nil
    if type(inner) ~= "table" or type(inner.payload) ~= "table" then
        return nil
    elseif inner.name == "program_status_changed" then
        return if (inner.payload.id or "") == "" then reported(inner.block_id, inner.payload.record) else nil
    elseif inner.name == "child_exited" then
        return exited(inner.block_id, inner.payload.exit_code)
    end
    return nil
end

local function open(ctx: host.Context, scope: task.Scope, options: Start): Session
    local id = rex(ctx, start({"new"}, options))

    -- The blocks of the session, none when it is gone.
    local function list(): {string}
        local output, status, problem = run(ctx, {"block", "ls", "-s", id, "-q", "--short=false"})
        if output == nil and status ~= NOT_FOUND then
            error(`rex block ls failed with status {status}: {problem}`, 0)
        end
        return if output == nil or output == "" then {} else string.split(output, "\n")
    end

    local arrived: {Report} = {}
    -- The keys of each block's reports that were delivered.
    local seen: {[string]: {[string]: boolean}} = {}
    local last: {[string]: string} = {}
    local function watch(block: string): string
        seen[block] = {}
        return block
    end

    local events = process.spawn(ctx, scope, {"rex", "events", "-s", id, "--json"})
    events.close_stdin()
    local listener = scope.spawn(function()
        local pending = ""
        while true do
            local chunk = events.read_stdout()
            if chunk == nil then
                break
            end
            local lines = string.split(pending .. chunk, "\n")
            pending = table.remove(lines) or ""
            for _, line in lines do
                local report = parse(line)
                if report ~= nil then
                    table.insert(arrived, report)
                end
            end
        end
    end)

    local first = list()[1]
    if first ~= nil then
        watch(first)
    else
        listener.cancel()
        events.signal("TERM")
        error(`{options.command[1]} ended at once`, 0)
    end

    -- What a look found and the events have not shown yet.
    local unconfirmed: {[string]: {report: Report, since: number}} = {}
    local checked = -math.huge
    local function check(now: number)
        checked = now
        local present: {[string]: boolean} = {}
        for _, block in list() do
            present[block] = true
        end
        for block, keys in seen do
            local report: Report? = nil
            if not present[block] then
                report = exited(block)
            else
                local output, status, problem = run(ctx, {"block", "call", "-s", id, "-b", block, "program_status"})
                if output ~= nil then
                    local records = (json.decode(output) :: any).records
                    if type(records) ~= "table" then
                        error(`rex block call gave no records: {output}`, 0)
                    end
                    for _, record in records do
                        report = report or reported(block, record)
                    end
                elseif status ~= NOT_FOUND then
                    error(`rex block call failed with status {status}: {problem}`, 0)
                end
            end
            if report == nil or keys[report.key] or last[block] == report.text then
                unconfirmed[block] = nil
            elseif unconfirmed[block] == nil or unconfirmed[block].report.key ~= report.key then
                unconfirmed[block] = {report = report, since = now}
            end
        end
    end

    local function deliver(report: Report): Event
        local block = report.event.block
        seen[block][report.key] = true
        last[block] = report.text
        unconfirmed[block] = nil
        return report.event
    end

    -- The next report that was not delivered before.
    local function take(now: number): Event?
        while #arrived > 0 do
            local report = table.remove(arrived, 1) :: Report
            local keys = seen[report.event.block]
            if keys ~= nil and not keys[report.key] then
                return deliver(report)
            end
        end
        for _, found in unconfirmed do
            if now - found.since >= GRACE then
                return deliver(found.report)
            end
        end
        return nil
    end

    local function detach()
        listener.cancel()
        events.signal("TERM")
    end

    return table.freeze({
        id = id,
        first = first,
        split = function(split: Split): string
            local argv = {"split", "--json", "-s", id, "--split", split.direction or "right"}
            if split.beside ~= nil then
                table.insert(argv, "-b")
                table.insert(argv, split.beside)
            end
            local created = json.decode(rex(ctx, start(argv, split))) :: any
            return watch(created.block_ids[1])
        end,
        wait = function(seconds: number, accept: (Event) -> boolean): Event?
            local deadline = os.clock() + seconds
            while true do
                local now = os.clock()
                local event = take(now)
                if event ~= nil then
                    if accept(event) then
                        return event
                    end
                elseif now >= deadline then
                    return nil
                elseif now - checked >= CHECK_EVERY then
                    check(now)
                else
                    scope.wait(TICK)
                end
            end
        end,
        capture = function(block: string): string
            return rex(ctx, {"capture", "-s", id, "-b", block, "--trim"})
        end,
        detach = detach,
        close = function()
            detach()
            local output, status, problem = run(ctx, {"kill", id})
            if output == nil and status ~= NOT_FOUND then
                error(`rex kill failed with status {status}: {problem}`, 0)
            end
        end,
    })
end

return {open = open}
