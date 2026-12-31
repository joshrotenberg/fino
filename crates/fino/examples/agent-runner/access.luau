--!strict
-- Turns the access part of a request into the arguments and environment of either CLI.
-- One request has to mean the same thing on both. access-check.luau compares them.
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")

export type Provider = "claude" | "codex"
export type Access = {
    access: "read" | "write",
    network: boolean,
    directories: {string},
    keep_env: {string},
    settings: "none" | "user" | "project",
}
export type Launch = {argv: {string}, env: {[string]: string | false}}

-- Claude ignores a setting it does not know, so an older version could start with less
-- protection than the request asks for. Codex refuses one, because of --strict-config.
local CLAUDE_MINIMUM = {2, 1, 341}

-- Relative to the home directory. A missing path is allowed.
local CREDENTIAL_PATHS = {
    ".ssh", ".gnupg", ".aws", ".azure", ".config/gcloud", ".kube", ".docker", ".okta",
    ".config/gh", ".config/git/credentials", ".git-credentials", ".netrc",
    ".npmrc", ".pypirc", ".cargo/credentials", ".cargo/credentials.toml", ".gem/credentials",
    ".vault-token", ".terraformrc", ".terraform.d/credentials.tfrc.json", ".pgpass",
    ".claude/.credentials.json", ".codex/auth.json",
}

local LOGIN: {[Provider]: {string}} = {
    claude = {"ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"},
    codex = {"CODEX_API_KEY", "CODEX_ACCESS_TOKEN"},
}

-- Set by an agent for the programs it starts.
local CALLER = {
    "AI_AGENT", "CLAUDECODE", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_REMOTE_SESSION_ID", "CLAUDE_CODE_SESSION_OWNER", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_PID", "CLAUDE_EFFORT", "CLAUDE_ENV_FILE", "CLAUDE_CODE_REMOTE",
    "CODEX_THREAD_ID", "CODEX_SESSION_ID", "CODEX_TOOL_CALL_ID", "CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED",
}

local SECRET_PARTS = {
    "TOKEN", "SECRET", "PASSWORD", "PASSWD", "PASSPHRASE", "CREDENTIAL", "APIKEY", "ASKPASS",
    "SSHPASS", "DATABASE_URL", "CONNECTION_STRING", "BW_SESSION",
}
local SECRET_WORDS = {KEY = true, KEYS = true, AUTH = true, PASS = true, PAT = true, PWD = true, DSN = true, COOKIE = true}

local function looksSecret(name: string): boolean
    local upper = name:upper()
    if upper == "PWD" or upper:find("MAX_[%w_]*TOKENS$") then
        return false
    end
    -- Git reads these as one numbered list, and a value can be an authorization header.
    if upper:find("^GIT_CONFIG_COUNT$") or upper:find("^GIT_CONFIG_KEY_%d+$")
        or upper:find("^GIT_CONFIG_VALUE_%d+$") or upper == "GIT_CONFIG_PARAMETERS" then
        return true
    end
    if upper:find("^OP_SESSION") then
        return true
    end
    for _, part in SECRET_PARTS do
        if upper:find(part, 1, true) then
            return true
        end
    end
    for word in upper:gmatch("%w+") do
        if SECRET_WORDS[word] then
            return true
        end
    end
    return false
end

-- Returns the variables to remove from the CLI, and the ones to hide from its commands.
local function filter(names: {string}, provider: Provider, keep: {string}): ({[string]: string | false}, {string})
    local kept, login, caller = {}, {}, {}
    for _, name in keep do kept[name] = true end
    for _, name in LOGIN[provider] do login[name] = true end
    for _, name in CALLER do caller[name] = true end
    local removed: {[string]: string | false} = {}
    local hidden: {string} = {}
    for _, name in names do
        if not kept[name] and (caller[name] or looksSecret(name)) then
            if not login[name] then
                removed[name] = false
            end
            table.insert(hidden, name)
        end
    end
    return removed, hidden
end

-- The absolute path of a directory without symbolic links.
local function resolve(ctx: host.Context, directory: string?): string
    local result = process.run(ctx, {"pwd", "-P"}, {cwd = directory, timeout = 5})
    local resolved = (result.stdout or ""):match("^(/.*)\n$")
    assert(result.success and resolved, "cannot resolve the directory")
    return resolved
end

-- Follows links in a credential path, for example into a directory of dotfiles.
-- Codex cannot start a command when a denied file is a link.
local function follow(ctx: host.Context, home: string, location: string): string
    local current = location
    local parent = path.dirname(ctx, location)
    if parent ~= home then
        -- A parent that is dangling, looping, no directory or unreadable leaves the path as it is.
        pcall(function()
            if fs.metadata(ctx, parent) then
                current = path.join(ctx, resolve(ctx, parent), assert(path.basename(ctx, location)))
            end
        end)
    end
    for _ = 1, 16 do
        -- read_link raises for a path that is missing or not a link, which ends the walk.
        local ok, nextLocation = pcall(function(): string
            local target = fs.read_link(ctx, current)
            local absolute = if target:sub(1, 1) == "/" then target
                else path.join(ctx, path.dirname(ctx, current), target)
            local name = assert(path.basename(ctx, absolute))
            return path.join(ctx, resolve(ctx, path.dirname(ctx, absolute)), name)
        end)
        if not ok then
            break
        end
        current = nextLocation
    end
    return current
end

local function inside(directory: string, parent: string): boolean
    return directory == parent or directory:sub(1, #parent + 1) == parent .. "/"
end

-- Git metadata of the writable directories. A linked worktree keeps it elsewhere.
local function gitDirectories(ctx: host.Context, directories: {string}): {string}
    local result: {string} = {}
    for _, directory in directories do
        table.insert(result, path.join(ctx, directory, ".git"))
        local ok, found = pcall(function()
            return process.run(ctx, {"git", "rev-parse", "--path-format=absolute", "--git-common-dir"},
                {cwd = directory, timeout = 5})
        end)
        local common = if ok and found.success then (found.stdout or ""):match("^(/.*)\n$") else nil
        if common then
            table.insert(result, common)
        end
    end
    return result
end

local function supported(ctx: host.Context, executable: string, options: process.SpawnOptions): boolean
    local spawned, output = false, ""
    pcall(task.with_timeout, ctx, 10, function()
        task.scope(ctx, function(scope)
            local child = process.spawn(ctx, scope, {executable, "--version"}, options)
            spawned = true
            child.close_stdin()
            output = child.read_stdout(4096) or ""
            scope.cancel()
        end)
        return true
    end)
    if not spawned then
        -- The launch itself reports a program that cannot start.
        return true
    end
    local major, minor, patch = output:match("^(%d+)%.(%d+)%.(%d+)")
    for index, part in {major, minor, patch} do
        local have = tonumber(part) or 0
        if have ~= CLAUDE_MINIMUM[index] then
            return have > CLAUDE_MINIMUM[index]
        end
    end
    return major ~= nil
end

local function claude(ctx: host.Context, executable: string, request: Access, cwd: string, hidden: {string}, denied: {string}): {string}
    local write = request.access == "write"
    local roots = {cwd, table.unpack(request.directories)}
    local readRules, variables = json.array() :: {string}, json.array() :: {{name: string, mode: string}}
    for _, location in denied do
        table.insert(readRules, "Read(/" .. location .. ")")
        table.insert(readRules, "Read(/" .. location .. "/**)")
    end
    for _, name in hidden do
        table.insert(variables, {name = name, mode = "deny"})
    end
    local everyHost = json.array({"*"})
    local settings = {
        permissions = {deny = readRules},
        sandbox = {
            enabled = true, failIfUnavailable = true,
            autoAllowBashIfSandboxed = true, allowUnsandboxedCommands = false,
            filesystem = {
                denyRead = json.array(denied),
                denyWrite = json.array(if write then gitDirectories(ctx, roots) else roots),
            },
            network = if request.network then {allowedDomains = everyHost} else {deniedDomains = everyHost, strictAllowlist = true},
            credentials = {envVars = variables},
        },
    }
    local tools = "Bash,Read,Glob,Grep" .. (if write then ",Edit,Write" else "")
        .. (if request.network then ",WebFetch,WebSearch" else "")
    local argv = {
        executable, "-p", "--output-format", "stream-json", "--verbose",
        "--permission-mode", if write then "acceptEdits" else "dontAsk",
        "--tools", tools, "--settings", json.encode(settings),
    }
    local function add(...: string)
        for _, value in {...} do table.insert(argv, value) end
    end
    if request.network then
        add("--allowedTools", "WebFetch,WebSearch")
    end
    if request.settings == "none" then
        add("--restricted", "--strict-mcp-config")
    else
        add("--setting-sources", if request.settings == "user" then "user" else "user,project,local")
    end
    for _, directory in request.directories do
        add("--add-dir", directory)
    end
    return argv
end

-- A TOML inline table. JSON strings are valid TOML basic strings for these values.
local function inline(entries: {{string}}): string
    local parts: {string} = {}
    for _, entry in entries do
        table.insert(parts, json.encode(entry[1]) .. "=" .. entry[2])
    end
    return "{" .. table.concat(parts, ",") .. "}"
end

local function codex(executable: string, request: Access, cwd: string, hidden: {string}, denied: {string}): {string}
    local write = request.access == "write"
    local files: {{string}} = {}
    for _, directory in if write then request.directories else {} do
        -- Codex reads these characters as a pattern, and a pattern can only deny.
        assert(not directory:find("[%*%?%[%]]"), "Codex cannot write to a directory with this name")
        table.insert(files, {directory, '"write"'})
        table.insert(files, {directory .. "/.git", '"read"'})
    end
    for _, location in denied do
        table.insert(files, {location, '"deny"'})
    end
    local profile = inline({
        {"extends", if write then '":workspace"' else '":read-only"'},
        {"filesystem", inline(files)},
        {"network", if request.network then "{enabled=true}" else "{enabled=false}"},
    })
    local trust = if request.settings == "project" then "trusted" else "untrusted"
    local argv = {executable, "exec", "--json", "--strict-config", "--skip-git-repo-check"}
    local function config(key: string, value: string)
        table.insert(argv, "-c")
        table.insert(argv, key .. "=" .. value)
    end
    config("approval_policy", '"never"')
    config("permissions.fino_runner", profile)
    config("default_permissions", '"fino_runner"')
    config("web_search", if request.network then '"live"' else '"disabled"')
    config("projects", inline({{cwd, inline({{"trust_level", json.encode(trust)}})}}))
    -- A login shell reads more startup files, which can export the removed variables again.
    config("allow_login_shell", "false")
    config("shell_environment_policy", inline({{"exclude", json.encode(json.array(hidden))}}))
    if request.settings == "none" then
        config("project_doc_max_bytes", "0")
        -- Apps are the account's connectors. They run outside the sandbox.
        config("features.apps", "false")
        table.insert(argv, "--ignore-user-config")
        table.insert(argv, "--ignore-rules")
    end
    table.insert(argv, "-")
    return argv
end

-- Raises for a request that cannot be honored. Returns nil for a CLI that is too old.
local function prepare(ctx: host.Context, provider: Provider, executable: string, directory: string?, request: Access): Launch?
    local cwd = resolve(ctx, directory)
    local directories: {string} = {}
    for _, extra in request.directories do
        table.insert(directories, resolve(ctx, extra))
    end
    local denied: {string} = {}
    local home = resolve(ctx, assert(env.get(ctx, "HOME"), "HOME is not set"))
    for _, location in CREDENTIAL_PATHS do
        table.insert(denied, follow(ctx, home, path.join(ctx, home, location)))
    end
    for _, place in {{"CLAUDE_CONFIG_DIR", ".credentials.json"}, {"CODEX_HOME", "auth.json"}} do
        local moved = env.get(ctx, place[1])
        if moved and moved ~= "" then
            table.insert(denied, follow(ctx, home, path.join(ctx, resolve(ctx, moved), place[2])))
        end
    end
    -- A credential file linked to /dev/null is empty, and commands need the device.
    for index = #denied, 1, -1 do
        if denied[index] == "/dev/null" then
            table.remove(denied, index)
        end
    end
    -- Claude keeps its working directories readable, so a denial could not hold there.
    for _, root in {cwd, table.unpack(directories)} do
        for _, location in denied do
            assert(not inside(root, location), "the request names a credential directory")
        end
    end
    local resolved = table.clone(request)
    resolved.directories = directories
    local removed, hidden = filter(env.names(ctx), provider, request.keep_env)
    if request.settings == "none" then
        -- Loads CLAUDE.md from the extra directories.
        removed.CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD = false
    end
    if provider == "claude" and not supported(ctx, executable, {cwd = directory, env = removed}) then
        return nil
    end
    local argv = if provider == "claude"
        then claude(ctx, executable, resolved, cwd, hidden, denied)
        else codex(executable, resolved, cwd, hidden, denied)
    return {argv = argv, env = removed}
end

return {prepare = prepare, looks_secret = looksSecret}
