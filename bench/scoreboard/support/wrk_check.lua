-- wrk script for the scoreboard: checks every response and prints one
-- machine-readable summary line.
--
--   wrk ... -s wrk_check.lua URL -- EXPECTED_BODY_FILE
--
-- A response counts as wrong when its status is not 200 or its body differs
-- from the bytes in EXPECTED_BODY_FILE. The harness fails the run when any
-- response is wrong, so a server cannot score by answering quickly and badly.

local threads = {}

function setup(thread)
    table.insert(threads, thread)
end

function init(args)
    local file = assert(io.open(args[1], "rb"))
    expected = file:read("*a")
    file:close()
    responses = 0
    wrong_status = 0
    wrong_body = 0
end

function response(status, _, body)
    responses = responses + 1
    if status ~= 200 then
        wrong_status = wrong_status + 1
    elseif body ~= expected then
        wrong_body = wrong_body + 1
    end
end

function done(summary, latency)
    local totals = { responses = 0, wrong_status = 0, wrong_body = 0 }
    for _, thread in ipairs(threads) do
        for name in pairs(totals) do
            totals[name] = totals[name] + thread:get(name)
        end
    end
    local errors = summary.errors
    io.write(string.format(
        'SCOREBOARD {"responses":%d,"wrong_status":%d,"wrong_body":%d,"duration_us":%d,"bytes":%d,'
            .. '"connect_errors":%d,"read_errors":%d,"write_errors":%d,"timeouts":%d,'
            .. '"p50_us":%d,"p99_us":%d,"max_us":%d}\n',
        totals.responses, totals.wrong_status, totals.wrong_body, summary.duration, summary.bytes,
        errors.connect, errors.read, errors.write, errors.timeout,
        latency:percentile(50), latency:percentile(99), latency.max
    ))
end
