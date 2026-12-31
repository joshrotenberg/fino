--!strict
-- The start, files and JSON groups with shell scripts for runtimes: what each
-- checks before a number counts.
local env = require("@fino/env")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local io_group = require("../lib/groups/io")
local json_group = require("../lib/groups/json")
local load = require("../lib/load")
local measure = require("../lib/measure")
local results = require("../lib/results")
local rows = require("../lib/rows")
local start_group = require("../lib/groups/start")
local support = require("./support")
local system = require("../lib/system")
local test = require("@fino/test")
local types = require("../lib/types")

local contains = support.contains

type Scripts = {[string]: {[string]: string}} -- shell source for each program and runtime
type Setup = {ctx: system.Context, directory: string, run: measure.Run}

local function executable(ctx: system.Context, file: string, source: string)
    fs.write(ctx, file, `#!/bin/sh\n{source}\n`)
    system.capture(ctx, {"chmod", "755", file})
end

-- Run a group on the columns `right` and `wrong` and return the finished rows.
local function finished(real: any, scripts: Scripts, group: (measure.Run) -> (), prepare: ((Setup) -> ())?): ({[string]: types.Row}, measure.Run)
    local ctx = support.quiet(real)
    local done: {[string]: types.Row} = {}
    local kept: {measure.Run} = {}
    support.with_directory(ctx, function(directory)
        local columns: {types.Runtime} = {}
        for _, id in {"right", "wrong"} do
            local column = support.column(id)
            column.command = {"/bin/sh", "{script}"}
            column.info.binary_bytes = 1000
            table.insert(columns, column)
        end
        for name, sources in scripts do
            fs.mkdir(ctx, `{directory}/stage/{name}`, {parents = true})
            for id, source in sources do
                fs.write(ctx, `{directory}/stage/{name}/{id}.sh`, source)
            end
        end
        local none: any = {}
        local run: measure.Run = {
            ctx = ctx, launcher = {ctx = ctx, scrub = {}}, settings = results.settings_from({quick = true}),
            runtimes = columns, manifest = none, cache = none, work = directory, stage = `{directory}/stage`,
            support = directory,
            load = load.new(load.readings(ctx)), unsupported = {}, rows = {}, notes = {}, problems = {}, task_yields = {},
            json_strictness = {},
        }
        if prepare ~= nil then
            prepare({ctx = ctx, directory = directory, run = run})
        end
        group(run)
        for _, row in run.rows do
            done[row.id] = rows.finish(row, columns, {}, 4)
        end
        table.insert(kept, run)
    end)
    return done, kept[1]
end

-- Put a script named `hyperfine` first in PATH.
local function with_hyperfine(real: any, source: string): (Setup) -> ()
    return function(setup)
        executable(setup.ctx, `{setup.directory}/hyperfine`, source)
        local changed: any = setup.ctx
        changed.env = {get = function(name: string): string?
            return if name == "PATH" then `{setup.directory}:{env.get(real, "PATH")}` else env.get(real, name)
        end}
    end
end

return {
    ["the hello script must print its line and nothing else"] = function(ctx)
        -- The arguments end with --export-json FILE COMMAND.
        local hyperfine = with_hyperfine(ctx, [[while [ $# -gt 2 ]; do shift; done
echo '{"results": [{"times": [0.004, 0.002, 0.003]}]}' >"$1"]])
        for _, source in {"echo Hello", "echo 'Hello, World!'; echo more", "echo 'Hello, World!'; exit 3", ":"} do
            local done = finished(ctx, {hello = {right = "echo 'Hello, World!'", wrong = source}}, start_group, hyperfine)
            local start = done["start-hello"]
            test.equal(start.cells.right.median, 0.003)
            test.equal(start.cells.right.n, 3)
            for _, id in {"start-hello", "start-rss"} do
                test.equal(done[id].cells.wrong.status, "failed")
                contains(done[id].cells.wrong.reason, "expected 'Hello, World!' on standard output")
            end
            test.equal(done["start-binary"].cells.wrong.median, 1000)
        end
    end,

    ["a start that hyperfine cannot time is a failure"] = function(ctx)
        local done = finished(ctx, {hello = {right = "echo 'Hello, World!'"}}, start_group,
            with_hyperfine(ctx, "echo the command failed >&2; exit 1"))
        test.equal(done["start-hello"].cells.right.status, "failed")
        contains(done["start-hello"].cells.right.reason, "hyperfine: the command failed")
        test.equal(done["start-hello"].cells.wrong.status, "unsupported")
    end,

    ["the files group checks what was written and what was listed"] = function(ctx)
        local size = 100 * 1024 * 1024
        local answer = `bytes={size} same=true write_seconds=1 read_seconds=1`
        local done = finished(ctx, {
            fileio = {
                right = `yes 0123456789abcdef | tr -d '\\n' | head -c {size} >"$1"; echo {answer}`,
                wrong = `truncate -s {size} "$1"; echo {answer}`,
            },
            listdir = {right = 'echo entries=$(ls "$1" | wc -l) seconds=1', wrong = "echo entries=9999 seconds=1"},
            spawn = {right = "echo ok=200 seconds=1", wrong = "echo ok=199 seconds=1"},
        }, io_group)
        for _, id in {"io-write", "io-read", "io-list", "io-spawn"} do
            test.equal(done[id].cells.right.status, "ok")
            test.equal(done[id].cells.wrong.status, "failed")
        end
        contains(done["io-read"].cells.wrong.reason, "the written file has the wrong contents")
        contains(done["io-list"].cells.wrong.reason, "expected entries=10000, got entries=9999")
    end,

    ["the JSON group compares the document that comes back"] = function(ctx)
        local document = '{"a": [1, 2.5], "b": {"c": "x"}, "d": 12345678901234567890}'
        local shorter = '{"a": [1, 2.5], "b": {"c": "x"}, "d": 123456789012345}'
        local answer = `echo bytes={#shorter} decode_seconds=0.5 encode_seconds=0.25`
        local pinned: {[string]: any} = {cut = 1, sha256 = hash.sha256(shorter)}
        local function prepare(setup: Setup)
            local data: {[string]: types.DataSpec} = {}
            fs.mkdir(setup.ctx, `{setup.directory}/data`)
            for _, name in json_group.DOCUMENTS do
                fs.write(setup.ctx, `{setup.directory}/data/{name}`, document)
                data[name] = {url = `https://example.invalid/{name}`, sha256 = hash.sha256(document), safe_integers = pinned :: any}
            end
            setup.run.manifest = {data = data} :: any
            setup.run.cache = {ctx = setup.ctx, directory = setup.directory, offline = true, log = function() end}
        end
        local scripts: Scripts = {json = {
            right = `cp "$1" "$2"; {answer}`,
            wrong = `sed 's/2.5/2.4/' "$1" >"$2"; {answer}`,
        }}
        local done, run = finished(ctx, scripts, json_group.group, prepare)
        test.equal(#run.problems, 0)
        test.equal(done["json-canada-decode"].cells.right.median, #shorter / 1e6 / 0.5)
        test.equal(done["json-canada-encode"].cells.right.median, #shorter / 1e6 / 0.25)
        contains(done["json-canada-decode"].cells.wrong.reason, "re-encoded output differs from the input document")
        test.equal(done["json-canada-encode"].cells.wrong.median, nil)
        scripts.json.wrong = `echo '\{' >"$2"; {answer}`
        done = finished(ctx, scripts, json_group.group, prepare)
        contains(done["json-canada-decode"].cells.wrong.reason, "is not readable JSON")
        -- The copy must be the one the manifest pins.
        pinned.sha256 = ("0"):rep(64)
        done, run = finished(ctx, scripts, json_group.group, prepare)
        test.equal(#run.problems, #json_group.DOCUMENTS)
        contains(run.problems[1], "manifest.json pins 1 cut and SHA-256 0000")
        test.equal(done["json-canada-decode"].cells.right.status, "skipped")
    end,
}
