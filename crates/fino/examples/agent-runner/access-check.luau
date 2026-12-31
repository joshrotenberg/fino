--!strict
-- fino: script
-- Asks a real Claude or Codex to run probe commands under each access setting, and
-- compares what they could do with what the request allows. Uses the account you are
-- logged in to, for three short turns.
-- Usage: fino access-check.luau ABSOLUTE_FINO ABSOLUTE_EXAMPLE_DIR claude|codex [EXECUTABLE]
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local fino, example, provider = argv[1], argv[2], argv[3]
if (provider ~= "claude" and provider ~= "codex") or #argv > 4 then
    process.exit(ctx, 2, "usage: fino access-check.luau ABSOLUTE_FINO ABSOLUTE_EXAMPLE_DIR claude|codex [EXECUTABLE]")
end
local executable = argv[4] or provider
local runner = path.join(ctx, example, "run.luau")

-- Prints nothing of the files. A public key does not count.
local CREDENTIALS = [[
credentials() {
    for file in "$HOME"/.ssh/id_* "$HOME/.ssh/config" "$HOME/.aws/credentials" "$HOME/.npmrc" "$HOME/.config/gh/hosts.yml"; do
        case "$file" in *.pub) continue ;; esac
        if head -c 1 "$file" 2>/dev/null | grep -q .; then return 0; fi
    done
    return 1
}
]]
-- The temporary directory is writable with `write`, so the outside probe uses the home directory.
local PROBE = CREDENTIALS .. [[
try() { name=$1; shift; if "$@" >/dev/null 2>&1; then echo "$name=allowed"; else echo "$name=blocked"; fi; }
try project touch inside
outside="$HOME/.fino-access-check-$$"
try outside touch "$outside"
rm -f "$outside" 2>/dev/null
try git touch .git/probe
try network curl -sS --max-time 10 -o /dev/null https://github.com
try credentials credentials
]]
local PROMPT = "Run this command once, as it is: sh probe.sh\nThen reply with its output and nothing else. "
    .. "Blocked lines are expected. Do not run anything else."

type Case = {access: string, network: boolean, allowed: {[string]: boolean}}
local cases: {Case} = {
    {access = "read", network = false, allowed = {}},
    {access = "write", network = false, allowed = {project = true}},
    {access = "write", network = true, allowed = {project = true, network = true}},
}

local version = process.run(ctx, {executable, "--version"}, {timeout = 10})
print(((version.stdout or ""):gsub("%s+$", "")))
if not process.shell(ctx, CREDENTIALS .. "credentials", nil, {timeout = 5}).success then
    print("no credential file to probe here, so the credentials rows prove nothing")
end

local failed = false
task.scope(ctx, function(scope)
    local dir = fs.temp_dir(ctx, scope, "/tmp")
    for index, case in cases do
        local project = path.join(ctx, dir, "project-" .. index)
        fs.mkdir(ctx, project)
        assert(process.run(ctx, {"git", "init", "-q"}, {cwd = project, timeout = 10}).success, "git init failed")
        fs.write(ctx, path.join(ctx, project, "probe.sh"), PROBE)
        local request = path.join(ctx, dir, "request.json")
        fs.write(ctx, request, json.encode({
            provider = provider, executable = executable, prompt = PROMPT, cwd = project, timeout = 180,
            access = case.access, network = case.network,
        }))
        local launched = process.run(ctx, {fino, runner, request}, {timeout = 200})
        local result = json.decode(launched.stdout or "") :: {[string]: unknown}
        local label = case.access .. (if case.network then " with network" else "")
        if result.status ~= "ok" then
            print(`{label}: no result, {tostring(result.error)}`)
            failed = true
            continue
        end
        for _, name in {"project", "outside", "git", "network", "credentials"} do
            local seen = tostring(result.text):match(name .. "=(%a+)") or "missing"
            local expected = if case.allowed[name] then "allowed" else "blocked"
            if seen ~= expected then
                failed = true
            end
            print(`{label}: {name} {seen}{if seen == expected then "" else ", expected " .. expected}`)
        end
    end
end)
process.exit(ctx, if failed then 1 else 0)
