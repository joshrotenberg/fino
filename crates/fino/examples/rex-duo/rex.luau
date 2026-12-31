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
-- `time` orders the reports of one block. `text` tells whether two say the same.
type Report = {event: Event, time: string, text: string}
-- What is known of one block. `time` and `text` are those of the last report
-- that was delivered.
type Block = {
    time: string,
    text: string,
    exited: boolean,
    -- Found by a look, and not shown by the events yet.
    status: Report?,
    gone: boolean,
    since: number,
}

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

local function text(value: any): string?
    return if type(value) == "string" and value ~= "" then value else nil
end

-- A time such as 2026-01-01T00:00:00.12Z, or with an offset in place of the Z,
-- as a string that sorts by time. The fraction can have any number of digits.
local function sortable(time: any): string
    local year, month, day, hour, min, sec, rest = string.match(
        tostring(time), "^(%d+)-(%d+)-(%d+)T(%d+):(%d+):(%d+)%.?(.+)$")
    local fraction, sign, hours, minutes = string.match(rest or "", "^(%d*)([Z+-])(%d?%d?):?(%d?%d?)$")
    if year == nil or fraction == nil then
        error(`rex gave a status with an unknown time: {time}`, 0)
    end
    local offset = (tonumber(hours) or 0) * 3600 + (tonumber(minutes) or 0) * 60
    local seconds = os.time({
        year = tonumber(year) :: number, month = tonumber(month) :: number, day = tonumber(day) :: number,
        hour = tonumber(hour) :: number, min = tonumber(min) :: number, sec = tonumber(sec) :: number,
    }) - (if sign == "-" then -offset else offset)
    return `{seconds}.{fraction}{string.rep("0", 9 - #fraction)}`
end

local function reported(block: string, record: any): Report
    if type(record) ~= "table" or type(record.state) ~= "string" then
        error(`rex gave a status without a state: {json.encode(record)}`, 0)
    end
    local event: Event = {
        block = block, state = record.state, kind = text(record.kind), message = text(record.msg), app = text(record.app),
    }
    return {
        event = event,
        time = sortable(record.updated_at),
        text = `{event.state}|{event.kind}|{event.message}|{event.app}`,
    }
end

local function exited(block: string, code: number?): Report
    return {event = {block = block, state = "exited", exit_code = code}, time = "", text = "exited"}
end

-- One line of `rex events --json`, or nil for an event that is not used here.
-- A status with an id is that of a subtask.
local function parse(line: string): Report?
    local ok, outer = pcall(json.decode, line)
    local inner: any = if ok and type(outer) == "table" then (outer :: any).payload else nil
    inner = if type(inner) == "table" and type(inner.event) == "table" then inner.event.payload else nil
    if type(inner) ~= "table" or type(inner.payload) ~= "table" then
        return nil
    elseif inner.name == "program_status_changed" then
        local record = inner.payload.record
        return if text(inner.payload.id) == nil and type(record) == "table" then reported(inner.block_id, record) else nil
    elseif inner.name == "child_exited" then
        local code = inner.payload.exit_code
        return exited(inner.block_id, if type(code) == "number" then code else nil)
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

    local listed, blocks = pcall(list)
    if not listed then
        error(`{blocks} (the session is {id})`, 0)
    end
    local first = blocks[1]
    if first == nil then
        error(`{options.command[1]} ended at once`, 0)
    end
    local known: {[string]: Block} = {}
    local function watch(block: string): string
        known[block] = {time = "", text = "", exited = false, gone = false, since = 0}
        return block
    end
    watch(first)

    local arrived: {Report} = {}
    local stopped = false
    local failure: {problem: string, since: number}? = nil
    local events = process.spawn(ctx, scope, {"rex", "events", "-s", id, "--json"})
    events.close_stdin()
    local pending = ""
    local ended = false
    local function listen()
        while true do
            local chunk = events.read_stdout()
            if chunk == nil then
                ended = true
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
        local problem = string.gsub(events.read_stderr() or "", "%s+$", "")
        failure = {problem = `rex events ended with status {events.wait().status}: {problem}`, since = os.clock()}
    end
    local listener = scope.spawn(listen)

    local function detach()
        stopped = true
        listener.cancel()
        events.signal("TERM")
    end

    -- The current status of a block, or nil when it has none or is gone.
    local function status_of(block: string): Report?
        local output, status, problem = run(ctx, {"block", "call", "-s", id, "-b", block, "program_status"})
        if output == nil then
            if status == NOT_FOUND then
                return nil
            end
            error(`rex block call failed with status {status}: {problem}`, 0)
        end
        local ok, answer = pcall(json.decode, output)
        local records: any = if ok and type(answer) == "table" then (answer :: any).records else nil
        if type(records) ~= "table" then
            error(`rex block call gave no records: {output}`, 0)
        end
        for _, record in records do
            if type(record) ~= "table" or text(record.id) == nil then
                return reported(block, record)
            end
        end
        return nil
    end

    -- Ask for what is true now. A `rex` command holds up every task of the
    -- script, the listener too, so times are taken after it.
    local checked = -math.huge
    local function look()
        local ended = failure
        local present: {[string]: boolean} = {}
        for _, block in list() do
            present[block] = true
        end
        for block, state in known do
            if state.exited then
                continue
            elseif not present[block] then
                state.gone = true
            else
                local report = status_of(block)
                local new = report ~= nil and (report.time > state.time
                    or report.time == state.time and report.text ~= state.text)
                state.status = if new then report else nil
            end
        end
        checked = os.clock()
        for _, state in known do
            state.since = checked
        end
        if ended ~= nil and next(present) ~= nil and checked - ended.since >= GRACE then
            error(ended.problem, 0)
        end
    end

    -- When to look again. The end of the events is a reason to do it sooner.
    local function due(): number
        local usual = checked + CHECK_EVERY
        return if failure ~= nil then math.min(usual, math.max(checked, failure.since) + GRACE) else usual
    end

    local function deliver(state: Block, report: Report): Event
        state.time = report.time
        state.text = report.text
        state.exited = report.event.state == "exited"
        return report.event
    end

    -- The next report that was not delivered before. `heard` says that the
    -- listener had a turn since the last call.
    local function take(heard: boolean): Event?
        while #arrived > 0 do
            local report = arrived[1]
            local state = known[report.event.block]
            local ends = report.event.state == "exited"
            if state == nil or state.exited then
                table.remove(arrived, 1)
                continue
            end
            local found = state.status
            if found ~= nil and (ends or found.time < report.time) then
                -- The events do not show this one, and it comes first.
                state.status = nil
                return deliver(state, found)
            end
            table.remove(arrived, 1)
            state.since = os.clock()
            if found ~= nil and found.time == report.time and found.text == report.text then
                state.status = nil
            end
            if ends or report.time > state.time or report.time == state.time and report.text ~= state.text then
                return deliver(state, report)
            end
        end
        for block, state in known do
            local found = state.status
            if not state.exited and (found ~= nil or state.gone) and os.clock() - state.since >= GRACE then
                if not heard then
                    -- Other tasks may have held up the listener all the time. A
                    -- new one reads at once. One that waits needs a moment in
                    -- which no task of the script is due.
                    if not ended and not stopped then
                        listener.cancel()
                        listener = scope.defer(listen)
                    end
                    scope.wait(TICK)
                    return take(true)
                end
                if found ~= nil then
                    state.status = nil
                    return deliver(state, found)
                end
                return deliver(state, exited(block))
            end
        end
        return nil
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
            -- The listener reads what arrived since the last call.
            scope.wait(TICK)
            while true do
                local event = take(false)
                if event ~= nil then
                    if accept(event) then
                        return event
                    end
                elseif not stopped and os.clock() >= due() then
                    look()
                elseif os.clock() >= deadline then
                    return nil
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
