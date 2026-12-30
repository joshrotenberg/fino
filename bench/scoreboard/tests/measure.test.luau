--!strict
-- What happens to the answer of a benchmark program or a server before it
-- counts as a result. The programs are shell scripts, the server is Fino's own
-- and `wrk` is a script that prints a report.
local env = require("@fino/env")
local fs = require("@fino/fs")
local http = require("../lib/groups/http")
local json = require("../lib/ordered-json")
local load = require("../lib/load")
local measure = require("../lib/measure")
local results = require("../lib/results")
local rows = require("../lib/rows")
local support = require("./support")
local system = require("../lib/system")
local test = require("@fino/test")
local types = require("../lib/types")

local same, contains = support.same, support.contains

local function run_in(ctx: system.Context, directory: string, columns: {types.Runtime}): measure.Run
    local none: any = {}
    return {
        ctx = ctx, launcher = {ctx = ctx, scrub = {}}, settings = results.settings_from({quick = true}),
        runtimes = columns, manifest = none, cache = none, work = directory, stage = directory,
        support = `{support.HERE}/support`, load = load.new(load.readings(ctx)), unsupported = {}, rows = {}, notes = {},
        problems = {}, task_yields = {}, json_strictness = {},
    }
end

-- Run a program `reps` times on three columns; each logs its launches. The
-- program of `odd` is the given one, the others answer 42.
local function measured(real: any, odd: string, reps: number, check: ((types.Runtime) -> string?)?): (types.Row, string)
    local ctx = support.quiet(real)
    local row = rows.new("vm-answer", "vm", "Answer", "s", "lower")
    local columns: {types.Runtime} = {}
    local launches = ""
    support.with_directory(ctx, function(directory)
        fs.mkdir(ctx, `{directory}/answer`)
        for _, id in {"odd", "lune", "zune"} do
            local column = support.column(id)
            column.command = {"/bin/sh", "{script}"}
            table.insert(columns, column)
            fs.write(ctx, `{directory}/answer/{id}.sh`, `echo {id} >>{directory}/launches\n`
                .. (if id == "odd" then odd else "echo result=42 seconds=0.5"))
        end
        measure.program(run_in(ctx, directory, columns), {
            name = "answer", args = function() return {} end, metrics = {{row = row, key = "seconds"}},
            expect = {result = "42"}, reps = reps, timeout = 20, check = check,
        })
        launches = fs.read(ctx, `{directory}/launches`):gsub("\n", " ")
    end)
    return rows.finish(row, columns, {}, 4), launches
end

-- A server that answers as it should until the file `loaded` is there.
local CHANGING = [[
--!strict
-- fino: script
local fs, host = require("@fino/fs"), require("@fino/host")
local http, task = require("@fino/http"), require("@fino/task")
local ctx, args = host.arguments(...)
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, tonumber(args[1]))
    while true do
        local exchange = server.accept()
        local json = exchange.target == "/json"
        local writer = exchange.respond(200, {
            {name = "content-type", value = if json then "application/json" else "text/plain"},
            {name = "server", value = "changing"},
        })
        local good = if json then '{"message":"Hello, World!"}' else "Hello, World!"
        writer.write(if fs.metadata(ctx, "loaded") then "tired" else good)
        writer.close()
    end
end)
]]

-- Run the HTTP group against Fino's own server, or the one given, with a `wrk`
-- that prints a report.
local function served(real: any, report: {[string]: number}, server: string?): {[string]: types.Cell}
    local ctx = support.quiet(real)
    local cells: {[string]: types.Cell} = {}
    support.with_directory(ctx, function(directory)
        local printed: {[string]: number} = {
            responses = 1000, duration_us = 2_000_000, p50_us = 100, p99_us = 900, wrong_status = 0, wrong_body = 0,
            connect_errors = 0, read_errors = 0, write_errors = 0, timeouts = 0,
        }
        for name, value in report do
            printed[name] = value
        end
        fs.write(ctx, `{directory}/wrk`, `#!/bin/sh\necho 'SCOREBOARD {json.encode(printed, 0)}'\n`
            .. (if server then `touch {directory}/loaded\n` else ""))
        system.capture(ctx, {"chmod", "755", `{directory}/wrk`})
        local with_path: any = ctx
        with_path.env = {get = function(name: string): string?
            return if name == "PATH" then `{directory}:{env.get(real, "PATH")}` else env.get(real, name)
        end}
        local column = support.column("fino-a", "fino")
        column.binary, column.programs = system.own_binary(ctx), {"fino"}
        local run = run_in(ctx, directory, {column})
        run.stage = `{support.HERE}/programs`
        if server ~= nil then
            run.stage = directory
            fs.mkdir(ctx, `{directory}/http`)
            fs.write(ctx, `{directory}/http/fino.luau`, server)
        end
        run.settings.http_connections = {8}
        http.group(run)
        for _, row in run.rows do
            cells[row.id] = rows.finish(row, {column}, {}, 4).cells["fino-a"]
        end
    end)
    return cells
end

return {
    ["the runtimes take turns and the first one rotates"] = function(ctx)
        local row, launches = measured(ctx, "echo result=42 seconds=0.5", 4)
        test.equal(launches, "odd lune zune lune zune odd zune odd lune odd lune zune ")
        test.equal(row.cells.odd.n, 4)
        same(measure.rotated({1, 2, 3}, 0), {1, 2, 3})
    end,

    ["a wrong answer is a failure, not a time"] = function(ctx)
        for source, reason in {
            ["echo result=41 seconds=0.1"] = "expected result=42, got result=41",
            ["echo seconds=0.1"] = "expected result=42, got result=nothing",
            ["echo result=42 seconds=fast"] = "program did not print seconds=",
            ["echo result=42 seconds=0.1; exit 3"] = "exit 3",
        } :: {[string]: string} do
            local row, launches = measured(ctx, source, 2)
            test.equal(row.cells.odd.status, "failed")
            test.equal(row.cells.odd.median, nil)
            contains(row.cells.odd.reason, reason)
            same(row.leaders, {"lune", "zune"})
            test.equal(launches, "odd lune zune lune zune ") -- it is not started again
        end
    end,

    ["what a program leaves behind is checked"] = function(ctx)
        local row = measured(ctx, "echo result=42 seconds=0.1", 1, function(runtime)
            return if runtime.id == "odd" then "the written file has the wrong contents" else nil
        end)
        test.equal(row.cells.odd.status, "failed")
        test.equal(row.cells.odd.reason, "the written file has the wrong contents")
        test.equal(row.cells.lune.status, "ok")
    end,

    ["an HTTP cell is the rate wrk reports"] = function(ctx)
        for _, cell in served(ctx, {timeouts = 5, read_errors = 3}) do
            test.equal(cell.status, "ok")
            test.equal(cell.median, 500)
            test.equal(cell.socket_errors, 8)
            test.equal(cell.p99_seconds, 0.0009)
        end
    end,

    ["one wrong response fails the HTTP cell"] = function(ctx)
        local wrong = served(ctx, {wrong_status = 1})
        for _, id in {"http-plaintext-8", "http-json-8"} do
            test.equal(wrong[id].status, "failed")
            contains(wrong[id].reason, "1 of 1,000 responses were wrong (1 by status, 0 by body)")
        end
        contains(served(ctx, {wrong_body = 2})["http-json-8"].reason, "(0 by status, 2 by body)")
        test.equal(served(ctx, {responses = 0})["http-json-8"].reason, "no responses")
    end,

    ["a server that answers wrongly after the load fails the HTTP cell"] = function(ctx)
        local cell = served(ctx, {}, CHANGING)["http-plaintext-8"]
        test.equal(cell.status, "failed")
        contains(cell.reason, 'after the run: body is "tired"')
    end,

    ["a reply that breaks the TechEmpower rules is a problem"] = function()
        local text_test, json_test = http.TESTS[1], http.TESTS[2]
        local function problem(body: string, changes: {[string]: any}?, kind: any?): string?
            local reply: any = {status = 200, body = body, headers = {
                ["content-type"] = if kind then "application/json" else "text/plain; charset=utf-8", server = "x",
                date = "now", ["content-length"] = "13",
            }}
            for name, value in changes or {} do
                if name == "status" then
                    reply.status = value
                else
                    reply.headers[name] = if value == "" then nil else value
                end
            end
            return http.reply_problem(kind or text_test, reply)
        end
        test.equal(problem("Hello, World!"), nil)
        test.equal(problem('{"message": "Hello, World!"}', nil, json_test), nil)
        test.equal(problem("Hello, World!", {["content-length"] = "", ["transfer-encoding"] = "chunked"}), nil)
        contains(problem("Hello, World!", {status = 503}), "status 503")
        contains(problem("hello"), "body is")
        contains(problem("Hello, World!", {["content-type"] = "text/html"}), "content-type is")
        contains(problem("Hello, World!", {server = ""}), "no server header")
        contains(problem("Hello, World!", {date = ""}), "no date header")
        contains(problem("Hello, World!", {["content-length"] = ""}), "neither content-length nor")
        contains(problem("{", nil, json_test), "body is not JSON")
        contains(problem('{"message":"Hello, World!","more":1}', nil, json_test), "body is")
    end,

    -- wrk runs its script with LuaJIT. The part that judges is plain Lua, so it
    -- runs here with stand-ins for the calls wrk and `io` provide.
    ["wrk's script counts wrong statuses and wrong bodies"] = function(ctx)
        support.with_directory(ctx, function(directory)
            fs.write(ctx, `{directory}/check.luau`, table.concat({
                "local io = {open = function() return {read = function() return 'right' end, close = function() end} end,",
                "    write = function(line) print(line) end}",
                support.read(ctx, "support/wrk_check.lua"),
                "init({'expected'})",
                "response(200, {}, 'right') response(200, {}, 'right') response(500, {}, 'right')",
                "response(404, {}, 'other') response(200, {}, 'other')",
                "local counts = {responses = responses, wrong_status = wrong_status, wrong_body = wrong_body}",
                "setup({get = function(_, name) return counts[name] end})",
                "setup({get = function(_, name) return if name == 'responses' then 10 else 0 end})",
                "done({duration = 7, bytes = 8, errors = {connect = 1, read = 2, write = 3, timeout = 4}},",
                "    {max = 9, percentile = function(_, at) return at end})",
            }, "\n"))
            local report = system.capture(ctx, {system.own_binary(ctx), `{directory}/check.luau`})
            same(json.decode(assert(report:match("^SCOREBOARD (%b{})"), report)), {
                responses = 15, wrong_status = 2, wrong_body = 1, duration_us = 7, bytes = 8, connect_errors = 1,
                read_errors = 2, write_errors = 3, timeouts = 4, p50_us = 50, p99_us = 99, max_us = 9,
            })
        end)
    end,
}
