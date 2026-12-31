--!strict
-- fino: script

local access = require("./access")
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")

local ctx, argv = host.arguments(...)
assert(#argv == 2 or (#argv == 3 and argv[3] == "access"), "usage: fino verify.luau ABSOLUTE_FINO ABSOLUTE_EXAMPLE_DIR [access]")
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

local SECRETS = {
    "GITHUB_TOKEN", "github_token", "MY_API_KEY", "OPENAI_API_KEY", "AWS_SECRET_ACCESS_KEY", "AWS_ACCESS_KEY_ID",
    "DB_PASS", "MYSQL_PWD", "PGPASSWORD", "DATABASE_URL", "SENTRY_DSN", "GH_PAT", "SSH_AUTH_SOCK", "GIT_ASKPASS",
    "GOOGLE_APPLICATION_CREDENTIALS", "GIT_CONFIG_COUNT", "GIT_CONFIG_KEY_0", "GIT_CONFIG_VALUE_0",
    "SSHPASS", "BW_SESSION", "OP_SESSION_team",
}
local ORDINARY = {"PATH", "PWD", "OLDPWD", "HOME", "LANG", "XAUTHORITY", "KEYBOARD", "DESKTOP_SESSION", "XDG_SESSION_ID", "MAX_THINKING_TOKENS", "GIT_CONFIG_GLOBAL"}
for _, name in SECRETS do assert(access.looks_secret(name), name .. " should be removed") end
for _, name in ORDINARY do assert(not access.looks_secret(name), name .. " should stay") end

-- The fixture shows what each CLI receives. access-check.luau shows what the CLIs do with it.
local function verifyAccess(command: {string}, parent: string)
    local home = path.join(ctx, parent, "home")
    fs.mkdir(ctx, path.join(ctx, home, ".ssh"), {parents = true})
    fs.mkdir(ctx, path.join(ctx, home, "dotfiles"))
    fs.write(ctx, path.join(ctx, home, "dotfiles/npmrc"), "")
    fs.symlink(ctx, "dotfiles/npmrc", path.join(ctx, home, ".npmrc"))
    fs.mkdir(ctx, path.join(ctx, home, "dotfiles/config/gh"), {parents = true})
    fs.symlink(ctx, "dotfiles/config", path.join(ctx, home, ".config"))
    fs.symlink(ctx, "/dev/null", path.join(ctx, home, ".netrc"))
    fs.symlink(ctx, "absent", path.join(ctx, home, ".cargo"))
    local extra = path.join(ctx, parent, "extra")
    fs.mkdir(ctx, extra)
    local work = path.join(ctx, parent, "work")
    fs.mkdir(ctx, work)
    local old = path.join(ctx, parent, "old-claude")
    fs.write_new(ctx, old, "#!/bin/sh\necho '2.1.340 (Claude Code)'\n", 0b111_101_101)
    local pattern = path.join(ctx, parent, "extra[1]")
    fs.mkdir(ctx, pattern)
    local variables: {[string]: string | false} = {
        HOME = home, PLAIN = "kept", GITHUB_TOKEN = "x", MY_API_KEY = "x", KEPT_TOKEN = "x",
        CLAUDECODE = "1", CODEX_THREAD_ID = "x", ANTHROPIC_API_KEY = "x", CODEX_API_KEY = "x",
        GIT_CONFIG_COUNT = false, CLAUDE_CONFIG_DIR = false, CODEX_HOME = false,
    }

    local function call(fields: {[string]: unknown}, expected: string?): {[string]: unknown}
        local request: {[string]: unknown} = {provider = "codex", prompt = "record", executable = fixture, cwd = work}
        for key, value in fields do request[key] = value end
        fs.write(ctx, path.join(ctx, parent, "access.json"), json.encode(request))
        local args = table.clone(command)
        table.insert(args, path.join(ctx, parent, "access.json"))
        local result = process.run(ctx, args, {timeout = 20, env = variables})
        local value = json.decode(result.stdout or "") :: {[string]: unknown}
        assert(value.error == (expected or json.null), ("%s: %s"):format(json.encode(fields), json.encode(value)))
        return value
    end
    local function recorded(name: string): string
        return fs.read(ctx, path.join(ctx, work, "recorded-" .. name))
    end
    local function has(text: string, part: string, label: string)
        assert(text:find(part, 1, true), ("%s: expected %s in %s"):format(label, part, text))
    end
    local function lacks(text: string, part: string, label: string)
        assert(not text:find(part, 1, true), ("%s: unexpected %s in %s"):format(label, part, text))
    end

    for _, provider in {"claude", "codex"} do
        for _, mode in {"read", "write"} do
            local label = provider .. " " .. mode
            -- read is the default, so the request leaves it out.
            call({provider = provider, access = if mode == "write" then mode else nil,
                directories = {extra}, keep_env = {"KEPT_TOKEN"}})
            local environment, arguments = "\n" .. recorded("environment"), recorded("arguments")
            for _, name in {"GITHUB_TOKEN", "MY_API_KEY", "CLAUDECODE", "CODEX_THREAD_ID",
                if provider == "claude" then "CODEX_API_KEY" else "ANTHROPIC_API_KEY"} do
                lacks(environment, "\n" .. name .. "=", label)
            end
            for _, name in {"PLAIN", "KEPT_TOKEN", if provider == "claude" then "ANTHROPIC_API_KEY" else "CODEX_API_KEY"} do
                has(environment, "\n" .. name .. "=", label)
            end
            local realWork = assert((process.run(ctx, {"pwd", "-P"}, {cwd = work}).stdout or ""):match("^(.*)\n$"))
            local realExtra = assert((process.run(ctx, {"pwd", "-P"}, {cwd = extra}).stdout or ""):match("^(.*)\n$"))
            local realHome = assert((process.run(ctx, {"pwd", "-P"}, {cwd = home}).stdout or ""):match("^(.*)\n$"))
            if provider == "claude" then
                local line = assert(arguments:match("\n%-%-settings\n([^\n]*)\n"), label .. ": no settings")
                local settings = json.decode(line) :: any
                local sandbox = settings.sandbox
                assert(sandbox.enabled and sandbox.failIfUnavailable and not sandbox.allowUnsandboxedCommands, label)
                assert(sandbox.network.deniedDomains[1] == "*" and sandbox.network.allowedDomains == nil, label)
                assert(table.find(sandbox.filesystem.denyRead, realHome .. "/.ssh"), label)
                assert(table.find(sandbox.filesystem.denyRead, realHome .. "/dotfiles/npmrc"), label)
                assert(table.find(settings.permissions.deny, "Read(/" .. realHome .. "/.ssh/**)"), label)
                local hidden = json.encode(sandbox.credentials.envVars)
                has(hidden, '"ANTHROPIC_API_KEY"', label)
                lacks(hidden, '"KEPT_TOKEN"', label)
                local writes = sandbox.filesystem.denyWrite
                assert(writes[1] == (if mode == "read" then realWork else realWork .. "/.git"), label)
                assert(writes[2] == (if mode == "read" then realExtra else realExtra .. "/.git"), label)
                has(arguments, if mode == "read"
                    then "--permission-mode\ndontAsk\n--tools\nBash,Read,Glob,Grep\n"
                    else "--permission-mode\nacceptEdits\n--tools\nBash,Read,Glob,Grep,Edit,Write\n", label)
                has(arguments, "\n--restricted\n--strict-mcp-config\n--add-dir\n" .. realExtra .. "\n", label)
            else
                has(arguments, "exec\n--json\n--strict-config\n", label)
                has(arguments, '\ndefault_permissions="fino_runner"\n', label)
                has(arguments, '{"extends"=' .. (if mode == "read" then '":read-only"' else '":workspace"'), label)
                has(arguments, '"' .. realHome .. '/.ssh"="deny"', label)
                has(arguments, '"' .. realHome .. '/dotfiles/npmrc"="deny"', label)
                lacks(arguments, '/.npmrc"', label)
                lacks(arguments, '"/dev/null"', label)
                has(arguments, '"network"={enabled=false}', label)
                has(arguments, '\napproval_policy="never"\n', label)
                has(arguments, '\nweb_search="disabled"\n', label)
                has(arguments, '{"' .. realWork .. '"={"trust_level"="untrusted"}}', label)
                has(arguments, "\n--ignore-user-config\n", label);
                (if mode == "write" then has else lacks)(arguments, '"' .. realExtra .. '"="write"', label)
                local exclude = assert(arguments:match("\nshell_environment_policy=([^\n]*)\n"), label)
                has(exclude, '"CODEX_API_KEY"', label)
                lacks(exclude, '"KEPT_TOKEN"', label)
            end
        end
        call({provider = provider, network = true, settings = "project"})
        local arguments = recorded("arguments")
        for _, part in if provider == "claude"
            then {'"allowedDomains":["*"]', "Grep,WebFetch,WebSearch\n", "\n--setting-sources\nuser,project,local\n"}
            else {'"network"={enabled=true}', '\nweb_search="live"\n', '"trust_level"="trusted"'} do
            has(arguments, part, provider .. " with network and project settings")
        end
        lacks(arguments, if provider == "claude" then "--restricted" else "--ignore-user-config", provider)
        call({provider = provider, settings = "user"})
        arguments = recorded("arguments")
        has(arguments, if provider == "claude" then "\n--setting-sources\nuser\n" else '"trust_level"="untrusted"', provider)
        call({provider = provider, prompt = "refuse"}, "not_started")
    end

    for _, fields in {
        {access = "all"}, {access = json.null}, {access = false}, {settings = false}, {network = "yes"}, {settings = "all"},
        {directories = extra}, {directories = {path.join(ctx, parent, "absent")}}, {directories = {1}},
        {directories = {path.join(ctx, home, ".ssh")}}, {cwd = path.join(ctx, home, ".ssh")}, {cwd = path.join(ctx, home, ".config/gh")},
        {keep_env = {"A=B"}}, {keep_env = {""}}, {sandbox = "off"},
    } :: {{[string]: unknown}} do
        call(fields, "invalid_request")
    end
    -- A home where the directory above several credential paths is a file.
    local plain = path.join(ctx, parent, "plain-home")
    fs.mkdir(ctx, plain)
    fs.write(ctx, path.join(ctx, plain, ".config"), "")
    variables.HOME = plain
    for _, provider in {"claude", "codex"} do call({provider = provider}) end
    variables.HOME = home
    call({access = "write", directories = {pattern}}, "invalid_request")
    call({provider = "claude", executable = old}, "unsupported_version")
    call({provider = "claude", executable = "./old-claude", cwd = parent}, "unsupported_version")
    call({provider = "claude", executable = "/bin/cat"}, "unsupported_version")
    call({provider = "claude", executable = path.join(ctx, parent, "absent")}, "spawn_failed")
    -- Codex rejects a setting it does not know, so its version is not read.
    call({provider = "codex", executable = old}, "invalid_stream")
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
    fs.mkdir(ctx, path.join(ctx, dir, "source"))
    verifyAccess({fino, source}, path.join(ctx, dir, "source"))
    if argv[3] == "access" then
        return
    end
    verify({fino, source}, dir)
    verifyLifecycle({fino, source})
    local bundle = path.join(ctx, dir, "agent-runner")
    local build = process.run(ctx, {fino, "build", source, "-o", bundle}, {timeout = 30})
    assert(build.success, tostring(build.stderr))
    verify({bundle}, dir)
    fs.mkdir(ctx, path.join(ctx, dir, "standalone"))
    verifyAccess({bundle}, path.join(ctx, dir, "standalone"))
    verifyLifecycle({bundle})
end)
print(if argv[3] == "access" then "agent runner access fixtures passed" else "agent runner fixtures passed for source and standalone")
