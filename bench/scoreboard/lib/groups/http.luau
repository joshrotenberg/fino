--!strict
-- HTTP: TechEmpower plaintext and JSON responses under wrk.
local fs = require("@fino/fs")
local http = require("@fino/http")
local json = require("@fino/json")
local launch = require("../launch")
local load = require("../load")
local measure = require("../measure")
local process = require("@fino/process")
local rows = require("../rows")
local runtimes = require("../runtimes")
local system = require("../system")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local text = require("../text")
local types = require("../types")

-- An HTTP cell is not ranked when more than this share of the requests of all
-- its runs together ended in a socket error (failed connect, read or write, or
-- a timeout). Its throughput is still shown.
local ERROR_LIMIT = 0.01

type Test = {id: string, title: string, content_type: string}

local TESTS: {Test} = {
    {id = "plaintext", title = "Plaintext", content_type = "text/plain"},
    {id = "json", title = "JSON", content_type = "application/json"},
}

-- Socket errors as a share of the requests wrk attempted.
local function socket_error_rate(responses: number, errors: number): number
    local attempted = responses + errors
    return if attempted > 0 then errors / attempted else 0
end

-- Decide once per cell, from the socket errors of all its runs pooled, whether
-- its throughput is ranked. The rate is always recorded. Above ERROR_LIMIT the
-- cell keeps its numbers and becomes `unranked`.
local function judge_socket_errors(cell: types.Cell)
    local errors, responses = cell.socket_errors or 0, cell.responses or 0
    local rate = socket_error_rate(responses, errors)
    cell.socket_error_rate = rate
    if rate > ERROR_LIMIT then
        cell.status = "unranked"
        cell.reason = `{text.grouped(errors)} socket errors against {text.grouped(responses)} responses over`
            .. ` {text.plural(cell.n or 0, "run")}: {string.format("%.2f%%", rate * 100)} of the requests, above the`
            .. ` {text.whole_percent(ERROR_LIMIT)} limit`
    end
end

export type Reply = {status: number, headers: {[string]: string}, body: string}

-- One GET with a deadline for the whole exchange. Raises when it fails.
local function get(ctx: system.Context, port: number, target: string, seconds: number): Reply
    local reply: Reply = {status = 0, headers = {}, body = ""}
    task.with_timeout(ctx, seconds, function()
        task.scope(ctx, function(scope)
            local response = http.request(ctx, scope, `http://127.0.0.1:{port}/{target}`)
            local chunks: {string} = {}
            for chunk in response.read do
                table.insert(chunks, chunk)
            end
            for _, header in response.headers do
                reply.headers[header.name:lower()] = header.value
            end
            reply.status = response.status
            reply.body = table.concat(chunks)
        end)
    end)
    return reply
end

-- What a response breaks of the TechEmpower requirements for the test type.
local function reply_problem(test: Test, reply: Reply): string?
    local headers = reply.headers
    local shown = `"{text.excerpt(text.valid_utf8(reply.body), 60)}"`
    if reply.status ~= 200 then
        return `status {reply.status}`
    end
    local content_type = (headers["content-type"] or ""):lower()
    if not text.starts_with(content_type, test.content_type) then
        return `content-type is "{content_type}"`
    end
    for _, required in {"server", "date"} do
        if headers[required] == nil then
            return `no {required} header`
        end
    end
    if headers["content-length"] == nil and headers["transfer-encoding"] == nil then
        return "neither content-length nor transfer-encoding"
    end
    if test.id == "plaintext" then
        return if reply.body == "Hello, World!" then nil else `body is {shown}`
    end
    local ok, value = pcall(json.decode, reply.body)
    if not ok then
        return `body is not JSON: {shown}`
    end
    local members = 0
    for _ in if type(value) == "table" then value :: {[any]: any} else {} do
        members += 1
    end
    return if members == 1 and (value :: any).message == "Hello, World!" then nil else `body is {shown}`
end

local function free_port(ctx: system.Context): number
    local port = 0
    task.scope(ctx, function(scope)
        port = tcp.listen(ctx, scope).address.port
    end)
    return port
end

local function peak_rss(ctx: system.Context, pid: number): number?
    local status = system.read_if_present(ctx, `/proc/{pid}/status`) or ""
    local kilobytes = tonumber(status:match("VmHWM:%s+(%d+) kB") or "")
    return if kilobytes then kilobytes * 1024 else nil
end

type Load = {
    responses: number, duration_us: number, p50_us: number, p99_us: number, wrong_status: number, wrong_body: number,
    connect_errors: number, read_errors: number, write_errors: number, timeouts: number,
}

-- Run wrk against a server and return the report wrk_check.lua prints.
local function wrk_once(run: measure.Run, wrk: string, url: string, connections: number, seconds: number, expected: string): Load
    local result = launch.capture(run.launcher, launch.own_session({
        wrk, `-t{run.settings.http_threads}`, `-c{connections}`, `-d{seconds}s`, "--timeout", "2s",
        "-s", `{run.support}/wrk_check.lua`, url, "--", expected,
    }), seconds + 60)
    local report = ("\n" .. result.kept):match("\nSCOREBOARD (%b{})")
    if result.exit ~= 0 or report == nil then
        error(`wrk failed: {launch.tail(run.launcher, result.kept)}`, 0)
    end
    return json.decode(report) :: any
end

type Load_run = {row: rows.Collector, test: Test, connections: number, wrk: string, script: string}

-- Start a server, check a response, load it, check again, and record the run.
-- Returns what went wrong.
local function serve_once(run: measure.Run, runtime: types.Runtime, wanted: Load_run): string?
    local ctx, settings = run.ctx, run.settings
    local log_file = `{run.work}/http-{runtime.id}.log`
    local port = free_port(ctx)
    local target = wanted.test.id
    local problem: string? = nil
    local exit: process.ExitStatus? = nil

    local function serve(scope: task.Scope, child: process.Child): string?
        scope.spawn(function()
            exit = child.wait()
        end)
        local function exited(): number?
            scope.wait(0.01) -- let the task above look
            return if exit then launch.exit_code(exit) else nil
        end
        local function output(): string
            local said = text.strip_ansi(text.valid_utf8(fs.read(ctx, log_file)))
            return launch.tail(run.launcher, said)
        end

        -- Wait until the server answers a request. A complete GET is used
        -- rather than a bare connection: a probe that connects and hangs up is
        -- enough to bring some servers down.
        local deadline = os.clock() + 10
        while not system.try(ctx, get, ctx, port, "plaintext", 2) do
            local code = exited()
            if code ~= nil then
                return `server exited with {code}: {output()}`
            elseif os.clock() > deadline then
                return `server did not answer on 127.0.0.1:{port} within 10 s`
            end
            scope.wait(0.02)
        end

        -- What the load measured, or what was wrong with an answer.
        local function measured(): Load | string
            local first = get(ctx, port, target, 5)
            local before = reply_problem(wanted.test, first)
            if before ~= nil then
                return `before the run: {before}`
            end
            local expected = `{run.work}/expected-body`
            fs.write(ctx, expected, first.body)
            local url = `http://127.0.0.1:{port}/{target}`
            if settings.http_warmup_seconds > 0 then
                wrk_once(run, wanted.wrk, url, wanted.connections, settings.http_warmup_seconds, expected)
            end
            local result = wrk_once(run, wanted.wrk, url, wanted.connections, settings.http_seconds, expected)
            local wrong = result.wrong_status + result.wrong_body
            if wrong > 0 then
                return `{text.grouped(wrong)} of {text.grouped(result.responses)} responses were wrong`
                    .. ` ({text.grouped(result.wrong_status)} by status, {text.grouped(result.wrong_body)} by body)`
            elseif result.responses == 0 then
                return "no responses"
            end
            local after = reply_problem(wanted.test, get(ctx, port, target, 5))
            return if after ~= nil then `after the run: {after}` else result
        end

        local ok, result = system.try(ctx, measured)
        -- Look at the server first: a client's error says less when it is gone.
        local code = exited()
        if code ~= nil then
            return text.trim(`server exited during the run (exit {code}) {output()}`)
        elseif not ok then
            error(result, 0)
        elseif type(result) == "string" then
            return result
        end
        rows.add(wanted.row, runtime.id, result.responses / (result.duration_us / 1e6), {
            socket_errors = result.connect_errors + result.read_errors + result.write_errors + result.timeouts,
            responses = result.responses,
        }, {
            p50_seconds = result.p50_us / 1e6,
            p99_seconds = result.p99_us / 1e6,
            server_rss_bytes = peak_rss(ctx, child.pid) or 0,
        })
        return nil
    end

    local argv = {log_file}
    local command = runtimes.argv(runtime, wanted.script, {port})
    table.move(command, 1, #command, 2, argv)
    local ok, failure = system.try(ctx, launch.with_child, run.launcher, 'log=$1; shift; exec "$@" >"$log" 2>&1 </dev/null', argv,
        {cwd = run.stage, env = runtimes.environment(runtime.env)} :: process.SpawnOptions,
        function(scope: task.Scope, child: process.Child)
            local served, result = system.try(ctx, serve, scope, child)
            problem = if served then result :: string? else text.failure_message(result)
            launch.stop(scope, child, function()
                return exit ~= nil
            end)
        end)
    return if ok then problem else text.failure_message(failure)
end

local function group(run: measure.Run)
    local settings = run.settings
    local wrk = system.which(run.ctx, "wrk")
    local all: {rows.Collector} = {}
    local wanted: {{row: rows.Collector, test: Test, connections: number}} = {}
    for _, test in TESTS do
        for _, connections in settings.http_connections do
            local row = measure.add_row(run, rows.new(`http-{test.id}-{connections}`, "http",
                `{test.title}, {text.grouped(connections)} connections`, "req/s", "higher",
                `wrk -t{settings.http_threads} -c{connections} -d{settings.http_seconds}s,`
                    .. ` median of {text.plural(settings.http_runs, "run")}; p50 and p99 latency below`))
            row.judge = judge_socket_errors
            table.insert(all, row)
            table.insert(wanted, {row = row, test = test, connections = connections})
        end
    end
    local scripts = measure.scripts_of(run, "http", all)
    if wrk == nil then
        table.insert(run.problems, "wrk is not installed: the HTTP rows were not measured")
        measure.skip(run, all, "wrk is not installed", scripts)
        return
    end
    local limit = system.open_file_limits(run.ctx)
    for _, entry in wanted do
        local row, connections = entry.row, entry.connections
        if limit < connections + 64 then
            measure.skip(run, {row}, `open-file limit {limit} is too low for {connections} connections`, scripts)
            continue
        end
        for rep = 0, settings.http_runs - 1 do
            for _, runtime in measure.rotated(run.runtimes, rep) do
                local script = scripts[runtime.id]
                if script == nil or rows.stopped(row, runtime.id) then
                    continue
                end
                -- The server is started and reaped inside.
                local problem = load.watch(run.load, {row.load}, runtime.id, function()
                    return serve_once(run, runtime, {
                        row = row, test = entry.test, connections = connections, wrk = wrk, script = script,
                    })
                end)
                if problem ~= nil then
                    measure.log(run, `  {row.id} {runtime.id}: failed: {problem}`)
                    rows.mark(row, runtime.id, "failed", problem)
                end
            end
        end
    end
end

return {
    ERROR_LIMIT = ERROR_LIMIT, TESTS = TESTS, judge_socket_errors = judge_socket_errors, reply_problem = reply_problem,
    group = group,
}
