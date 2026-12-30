--!strict
-- Running a program: its output, its time limit and what it leaves behind.
local fs = require("@fino/fs")
local guard = require("../lib/guard")
local launch = require("../lib/launch")
local process = require("@fino/process")
local support = require("./support")
local system = require("../lib/system")
local task = require("@fino/task")
local test = require("@fino/test")

local function run(ctx: system.Context, source: string, timeout: number?, scrub: {string}?): launch.Outcome
    return launch.run({ctx = ctx, scrub = scrub or {}}, {"/bin/sh", "-c", source}, timeout or 20)
end

-- A process that ended but that its parent has not waited for is in state Z.
local function is_running(ctx: system.Context, pid: number): boolean
    local state = (system.read_if_present(ctx, `/proc/{pid}/stat`) or ""):match("^.*%) (%a)")
    return state ~= nil and state ~= "Z"
end

-- Start tests/long_run.luau, stop it with a signal when its program runs, and
-- check that the program ends and the harness's directory in `work` goes away.
local function stop_harness(ctx: system.Context, signal: process.SignalName, session: string)
    support.with_directory(ctx, function(directory)
        fs.mkdir(ctx, `{directory}/work`)
        local pid = 0
        task.scope(ctx, function(scope)
            local child = process.spawn(ctx, scope,
                {system.own_binary(ctx), `{support.HERE}/tests/long_run.luau`, directory, session})
            child.close_stdin()
            local waited = 0
            while pid == 0 and waited < 20 do
                waited += scope.wait(0.02)
                pid = tonumber(system.read_if_present(ctx, `{directory}/pid`) or "") or 0
            end
            assert(pid > 0, "the program did not start")
            child.signal(signal)
            child.wait()
            waited = 0
            while (is_running(ctx, pid) or #fs.list(ctx, `{directory}/work`) > 0) and waited < 5 do
                waited += scope.wait(0.02)
            end
        end)
        assert(not is_running(ctx, pid), `{signal}, {session} session: the program still runs`)
        assert(#fs.list(ctx, `{directory}/work`) == 0, `{signal}, {session} session: the directory is still there`)
    end)
end

return {
    ["the values of a program that worked"] = function(ctx)
        local outcome = run(ctx, "echo 'seconds=1.5 done=3'; echo note=x >&2")
        test.equal(outcome.status, "ok")
        support.same(outcome.values, {seconds = "1.5", done = "3", note = "x"})
    end,

    ["a failure quotes the output, without the harness's own directories"] = function(ctx)
        local outcome = run(ctx, "echo 'in /work/dir/a.luau: broken'; exit 3", nil, {"/work/dir/"})
        test.equal(outcome.status, "failed")
        test.equal(outcome.reason, "exit 3: in a.luau: broken")
        test.equal(run(ctx, "kill -s KILL $$").reason, "exit -9: ")
        support.contains(launch.run({ctx = ctx, scrub = {}}, {"/nonexistent"}, 5).reason, "exit 127")
    end,

    ["a program that takes too long is a timeout with what it printed"] = function(ctx)
        local began = os.clock()
        local outcome = run(ctx, "echo started; sleep 30", 0.3)
        test.equal(outcome.status, "timeout")
        test.equal(outcome.reason, "no result within 0.3 s; it printed: started")
        assert(os.clock() - began < 5)
    end,

    ["a program that ignores TERM is killed"] = function(ctx)
        local began = os.clock()
        test.equal(run(ctx, "trap '' TERM; while :; do sleep 0.1; done", 0.2).status, "timeout")
        assert(os.clock() - began < 10)
    end,

    ["output without end is dropped, not kept"] = function(ctx)
        local outcome = run(ctx, "head -c 9000000 /dev/zero | tr '\\0' x; exit 1")
        test.equal(outcome.status, "failed")
        test.equal(#outcome.output, launch.OUTPUT_LIMIT)
        support.contains(outcome.reason, "(9,000,000 bytes of output; only the start was kept)")
    end,

    -- SIGTERM ends Fino without its cleanup; the guard is the shell that does it.
    ["a harness that is stopped leaves no program and no directory"] = function(ctx)
        for _, signal in {"INT", "TERM", "KILL"} :: {process.SignalName} do
            for _, session in {"shared", "own"} do
                stop_harness(ctx, signal, session)
            end
        end
    end,

    ["a program in a session of its own reports its status and ends with the harness's TERM"] = function(ctx)
        local launcher: launch.Launcher = {ctx = ctx, scrub = {}}
        local function session(pid: string?): string?
            return (system.read_if_present(ctx, `/proc/{pid}/stat`) or ""):match("^.*%) %a %d+ %d+ (%d+)")
        end
        local shown = launch.capture(launcher, launch.own_session({"sh", "-c", 'cut -d" " -f1,6 "/proc/$$/stat"; exit 7'}))
        test.equal(shown.exit, 7)
        local pid, own = shown.kept:match("^(%d+) (%d+)")
        test.equal(own, pid)
        assert(own ~= session("self"), "the program is in the harness's session")

        local stopped = launch.capture(launcher, launch.own_session({"sh", "-c", "echo $$; exec sleep 60"}), 0.5)
        test.equal(stopped.timed_out, true)
        local left = assert(tonumber(stopped.kept:match("^%d+")))
        for _ = 1, 40 do
            if not is_running(ctx, left) then
                return
            end
            process.shell(ctx, "sleep 0.05")
        end
        error("the program is still running")
    end,

    ["the guard forgets a program that ended"] = function(ctx)
        task.scope(ctx, function(scope)
            local watchman = guard.start(ctx, scope)
            watchman.started(999_999_999)
            watchman.ended(999_999_999)
            scope.cancel()
        end)
    end,
}
