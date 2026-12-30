-- Stand-in for luau-lang/luau's bench/bench_support.lua, written for the
-- scoreboard. It keeps upstream's contract: `runCode(f, description)` calls
-- `f` several times and prints
--
--     |><|description|><|ms|><|ms...||_||
--
-- with one time per call. A benchmark that returns a number reports that
-- duration (seconds) itself; otherwise the whole call is timed. Unlike
-- upstream, every run is printed unsorted and none is dropped: the harness
-- pools runs across interleaved launches and takes the median.
--
-- No runtime collects garbage between calls. A full collection cannot be
-- asked for everywhere (Lune and Seal reject `collectgarbage()` and
-- `collectgarbage("collect")`; Zune and Lute have no `collectgarbage`), so it
-- is asked for nowhere, and a call may pay for garbage the one before it made.
local bench = {}

bench.runs = tonumber("__RUNS__") -- the harness puts the number here
bench.extraRuns = 0

function bench.runCode(f, description)
    local times = table.create(bench.runs)
    for _ = 1, bench.runs do
        local started = os.clock()
        local result = f()
        local finished = os.clock()
        if type(result) ~= "number" then
            result = finished - started
        end
        table.insert(times, string.format("%.6f", result * 1000))
    end
    print("|><|" .. description .. "|><|" .. table.concat(times, "|><|") .. "||_||")
end

return bench
