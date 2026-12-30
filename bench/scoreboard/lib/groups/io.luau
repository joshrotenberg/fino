--!strict
-- Files and processes: one large file, a large directory and many processes.
local fs = require("@fino/fs")
local measure = require("../measure")
local rows = require("../rows")
local system = require("../system")
local text = require("../text")

local FILE_BYTES = 100 * 1024 * 1024
-- The file the program writes: "0123456789abcdef", repeated to FILE_BYTES.
local FILE_SHA256 = "5bd62fc9bf2d86651969d44c6a68d4cb2be54a240353ad78465bee731da7cd64"
local ENTRIES = 10_000

return function(run: measure.Run)
    local ctx, reps, timeout = run.ctx, run.settings.reps, run.settings.timeout
    local launches = text.plural(reps, "launch")
    local target = `{run.work}/io.bin`
    local detail = `one call for the whole file; in-script time, median of {launches}`
    local write = measure.add_row(run, rows.new("io-write", "io", "Write a 100 MiB file", "s", "lower", detail))
    local read = measure.add_row(run, rows.new("io-read", "io", "Read a 100 MiB file", "s", "lower", detail))
    measure.program(run, {
        name = "fileio",
        args = function() return {target} end,
        metrics = {{row = write, key = "write_seconds"}, {row = read, key = "read_seconds"}},
        expect = {bytes = tostring(FILE_BYTES), same = "true"},
        reps = reps,
        timeout = timeout,
        check = function()
            local found = fs.metadata(ctx, target)
            if found == nil or found.size ~= FILE_BYTES then
                return `the written file does not have {text.grouped(FILE_BYTES)} bytes`
            elseif system.sha256_file(ctx, target) ~= FILE_SHA256 then
                return "the written file has the wrong contents"
            end
            fs.remove_file(ctx, target)
            return nil
        end,
    })
    system.remove(ctx, target)

    local directory = `{run.work}/ten-thousand-files`
    fs.mkdir(ctx, directory)
    for index = 0, ENTRIES - 1 do
        fs.write(ctx, string.format("%s/file-%05d.txt", directory, index), "")
    end
    local list = measure.add_row(run, rows.new("io-list", "io", `List a {text.grouped(ENTRIES)}-file directory`, "s",
        "lower", `time per listing over 20 listings, median of {launches}`))
    measure.program(run, {
        name = "listdir",
        args = function() return {directory} end,
        metrics = {{row = list, key = "seconds"}},
        expect = {entries = tostring(ENTRIES)},
        reps = reps,
        timeout = timeout,
    })
    system.remove(ctx, directory)

    local spawn = measure.add_row(run, rows.new("io-spawn", "io", "Spawn 200 processes", "s", "lower",
        `/bin/true, one at a time; in-script time, median of {launches}`))
    measure.program(run, {
        name = "spawn",
        args = function() return {} end,
        metrics = {{row = spawn, key = "seconds"}},
        expect = {ok = "200"},
        reps = reps,
        timeout = timeout,
    })
end
