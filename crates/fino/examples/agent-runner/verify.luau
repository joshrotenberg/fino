--!strict
-- fino: script

local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")

local ctx, argv = host.arguments(...)
assert(#argv == 2, "usage: fino verify.luau ABSOLUTE_FINO ABSOLUTE_EXAMPLE_DIR")
local fino, example = argv[1], argv[2]
local source = path.join(ctx, example, "run.luau")
local fixture = path.join(ctx, example, "provider-fixture.sh")

type Case = {prompt: string, status: string, text: string, code: number?, error: string?}
local cases: {Case} = {
    {prompt = '-fixture\nliteral "prompt"; $HOME', status = "ok", text = "fixture answer", code = 0},
    {prompt = "provider-failed", status = "error", text = "partial answer", code = 0, error = "provider_failed"},
    {prompt = "child-exit", status = "error", text = "fixture answer", code = 7, error = "child_exit"},
    {prompt = "malformed", status = "error", text = "partial answer", code = 0, error = "invalid_stream"},
    {prompt = "missing-completion", status = "error", text = "partial answer", code = 0, error = "missing_completion"},
    {prompt = "output-limit", status = "error", text = "partial answer", error = "output_limit"},
    {prompt = "stdout-limit", status = "error", text = "partial answer", error = "output_limit"},
    {prompt = "timeout", status = "timeout", text = "partial answer", error = "deadline_exceeded"},
}

local function verify(command: {string}, dir: string)
    local requestPath = path.join(ctx, dir, "request.json")
    local pidPath = path.join(ctx, dir, "child.pid")
    local function launch(expectedStatus: number, requestArg: string?): {[string]: unknown}
        local args = table.clone(command)
        if requestArg then
            table.insert(args, requestArg)
        end
        local checked = process.run(ctx, args, {cwd = dir, timeout = 7, max_output = 65536})
        assert(checked.status == expectedStatus and checked.stderr == "",
            ("expected launcher status %d, got %d: %s"):format(expectedStatus, checked.status, checked.stderr or ""))
        local line = assert((checked.stdout or ""):match("^([^\n]+)\n$"), "expected one complete JSON line")
        return json.decode(line) :: {[string]: unknown}
    end

    local function call(request: unknown, expectedStatus: number): {[string]: unknown}
        fs.write(ctx, requestPath, json.encode(request))
        return launch(expectedStatus, "request.json")
    end

    local function assertInvalid(result: {[string]: unknown}, expectedError: string)
        assert(result.provider == json.null and result.status == "error" and result.text == ""
            and result.exit_code == json.null and result.error == expectedError,
            ("expected %s, got %s"):format(expectedError, json.encode(result)))
    end

    assertInvalid(launch(2), "invalid_request")
    assertInvalid(launch(2, "absent.json"), "invalid_request")
    fs.write(ctx, requestPath, "{")
    assertInvalid(launch(2, "request.json"), "invalid_request")
    for _, invalidTimeout in {0, -0.5, 0.0005, 1800.5, "0.5", json.null} do
        assertInvalid(call({provider = "codex", prompt = "unused", executable = fixture, timeout = invalidTimeout}, 2),
            "invalid_request")
    end
    assertInvalid(call({provider = "codex", prompt = "unused", executable = fixture, timeout_ms = 500}, 2),
        "obsolete_timeout_ms")
    assertInvalid(call({provider = "codex", prompt = "unused", executable = fixture, timeout_ms = json.null, timeout = 1}, 2),
        "obsolete_timeout_ms")
    local missing = call({provider = "codex", prompt = "unused", executable = path.join(ctx, dir, "evaluation deadline exceeded")}, 1)
    assert(missing.provider == "codex" and missing.status == "error" and missing.error == "spawn_failed")

    for _, provider in {"claude", "codex"} do
        for _, case in cases do
            local expectedStatus = if case.status == "ok" then 0 elseif case.status == "timeout" then 124 else 1
            local result = call({
                provider = provider, prompt = case.prompt, executable = fixture, cwd = dir,
                timeout = if case.status == "timeout" then 0.5 elseif case.status == "ok" then nil else 5,
            }, expectedStatus)
            if case.status == "timeout" then
                local pid = assert(fs.read(ctx, pidPath):match("^([1-9]%d*)\n$"), "fixture must record its PID")
                local probe = process.run(ctx, {"/bin/kill", "-0", pid}, {timeout = 1, env = {LC_ALL = "C"}})
                assert(not probe.success and (probe.stderr or ""):find("No such process", 1, true),
                    "fixture child was still present when the runner returned")
                fs.remove_file(ctx, pidPath)
            end
            local expectedCode = if case.code == nil then json.null else case.code
            local expectedError = if case.error == nil then json.null else case.error
            assert(result.provider == provider and result.status == case.status and result.text == case.text
                and result.exit_code == expectedCode and result.error == expectedError,
                ("%s %s returned %s"):format(provider, case.status, json.encode(result)))
        end
    end
end

local function verifyLifecycle(command: {string})
    for _, provider in {"claude", "codex"} do
        for _, mode in {"timeout-tree", "timeout-after-exit", "term-tree"} do
            task.with_timeout(ctx, 10, function()
                task.scope(ctx, function(scope)
                    local dir = fs.temp_dir(ctx, scope, "/tmp")
                    local label = provider .. " " .. mode
                    local fifo = process.run(ctx, {"/usr/bin/mkfifo", "witness"}, {cwd = dir, timeout = 2})
                    assert(fifo.success, label .. ": " .. (fifo.stderr or "mkfifo failed"))
                    local witness = process.spawn(ctx, scope, {"/bin/cat", "witness"}, {cwd = dir})
                    fs.write(ctx, path.join(ctx, dir, "request.json"), json.encode({
                        provider = provider, prompt = mode, executable = fixture, cwd = dir,
                        timeout = if mode == "term-tree" then 15 else 2,
                    }))
                    local args = table.clone(command)
                    table.insert(args, "request.json")

                    if mode == "term-tree" then
                        local runner = process.spawn(ctx, scope, args, {cwd = dir})
                        assert(witness.read_stdout(1) == "r", label .. ": fixture never became ready")
                        assert(runner.signal("TERM"), label .. ": could not signal fixture runner")
                        local exited = runner.wait()
                        assert(exited.status == 143 and exited.signal == nil, label .. ": expected a clean exit with status 143")
                    else
                        local result = process.run(ctx, args, {cwd = dir, timeout = 7, max_output = 65536})
                        assert(result.status == 124 and result.stderr == "", label .. ": expected launcher status 124")
                        local line = assert((result.stdout or ""):match("^([^\n]+)\n$"),
                            label .. ": expected one complete JSON line")
                        local value = json.decode(line) :: {[string]: unknown}
                        assert(value.provider == provider and value.status == "timeout" and value.text == "partial answer"
                            and value.error == "deadline_exceeded", label .. ": " .. line)
                    end

                    if mode ~= "term-tree" then
                        assert(witness.read_stdout(1) == "r", label .. ": fixture never became ready")
                    end
                    -- EOF proves every writer closed, even when the system has not reaped an orphan yet.
                    assert(witness.read_stdout(1) == nil and witness.wait().success,
                        label .. ": expected the witness to close")
                end)
            end)
        end
    end
end

task.scope(ctx, function(scope)
    local dir = fs.temp_dir(ctx, scope, "/tmp")
    verify({fino, source}, dir)
    verifyLifecycle({fino, source})
    local bundle = path.join(ctx, dir, "agent-runner")
    local build = process.run(ctx, {fino, "build", source, "-o", bundle}, {timeout = 30})
    assert(build.success, tostring(build.stderr))
    verify({bundle}, dir)
    verifyLifecycle({bundle})
end)
print("agent runner fixtures passed for source and standalone")
