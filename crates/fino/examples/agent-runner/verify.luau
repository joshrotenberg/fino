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
    local function call(request: unknown): {[string]: unknown}
        fs.write(ctx, requestPath, json.encode(request))
        local args = table.clone(command)
        table.insert(args, "request.json")
        local checked = process.run(ctx, args, {cwd = dir, timeout_ms = 7000, max_output = 65536})
        assert(checked.success and checked.stderr == "", tostring(checked.stderr))
        return json.decode(assert(checked.stdout)) :: {[string]: unknown}
    end

    local invalid = call({provider = "codex", prompt = "unused", timeout_ms = 0})
    assert(invalid.provider == json.null and invalid.status == "error" and invalid.error == "invalid_request")
    local missing = call({provider = "codex", prompt = "unused", executable = path.join(ctx, dir, "evaluation deadline exceeded")})
    assert(missing.provider == "codex" and missing.status == "error" and missing.error == "spawn_failed")

    for _, provider in {"claude", "codex"} do
        for _, case in cases do
            local result = call({
                provider = provider, prompt = case.prompt, executable = fixture, cwd = dir,
                timeout_ms = if case.status == "timeout" then 500 else 5000,
            })
            if case.status == "timeout" then
                local pid = assert(fs.read(ctx, pidPath):match("^([1-9]%d*)\n$"), "fixture must record its PID")
                local probe = process.run(ctx, {"/bin/kill", "-0", pid}, {timeout_ms = 1000, env = {LC_ALL = "C"}})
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

task.scope(ctx, function(scope)
    local dir = fs.temp_dir(ctx, scope, "/tmp")
    verify({fino, source}, dir)
    local bundle = path.join(ctx, dir, "agent-runner")
    local build = process.run(ctx, {fino, "build", source, "-o", bundle}, {timeout_ms = 30_000})
    assert(build.success, tostring(build.stderr))
    verify({bundle}, dir)
end)
print("agent runner fixtures passed for source and standalone")
