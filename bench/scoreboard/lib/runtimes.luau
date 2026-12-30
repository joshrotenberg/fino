--!strict
-- The columns: the Fino binaries on the command line and the pinned runtimes
-- of the manifest, and how each runs a benchmark program.
local fetch = require("./fetch")
local fs = require("@fino/fs")
local json = require("./ordered-json")
local launch = require("./launch")
local process = require("@fino/process")
local system = require("./system")
local text = require("./text")
local types = require("./types")

export type Labelled = {label: string, path: string}

export type Selection = {
    fino: {Labelled},
    baseline: string?,
    runtimes: {string}?, -- pinned runtimes to include; all of them when absent
}

local function argv(runtime: types.Runtime, script: string, args: {string | number}?): {string}
    local result: {string} = {}
    for _, part in runtime.command do
        table.insert(result, text.fill(part, {bin = runtime.binary, script = script}))
    end
    for _, argument in args or {} do
        table.insert(result, tostring(argument))
    end
    return result
end

local function environment(own: {[string]: string}): {[string]: string | false}
    local result: {[string]: string | false} = {NO_COLOR = "1"}
    for name, value in own do
        result[name] = value
    end
    return result
end

-- Run one benchmark program to completion and parse what it printed.
local function run(launcher: launch.Launcher, runtime: types.Runtime, script: string, args: {string | number},
    timeout: number, directory: string): launch.Outcome
    return launch.run(launcher, argv(runtime, script, args), timeout, {cwd = directory, env = environment(runtime.env)})
end

-- The program of a row a runtime runs: the first of its file stems that has one.
local function find_program(ctx: system.Context, runtime: types.Runtime, stage: string, row: string): string?
    local directory = `{stage}/{row}`
    local entries = if system.is_directory(ctx, directory) then fs.list(ctx, directory) else {}
    for _, stem in runtime.programs do
        for _, entry in entries do
            if text.starts_with(entry.name, `{stem}.`) then
                return `{directory}/{entry.name}`
            end
        end
    end
    return nil
end

-- What a binary prints when it is asked for its version, and why it did not
-- work when it did not.
local function version_text(ctx: system.Context, command: {string}, own: {[string]: string}): (string, string?)
    local ok, result = system.try(ctx, process.run, ctx, command,
        {timeout_ms = 30_000, env = environment(own)} :: process.RunOptions)
    if not ok then
        return "", `does not start: {text.failure_message(result)}`
    end
    local printed = text.strip_ansi(text.valid_utf8((result.stdout or "") .. (result.stderr or "")))
    return printed, if result.success then nil else `exit {result.status}: {text.excerpt(printed, 200)}`
end

local function size_of(ctx: system.Context, file: string): number
    return assert((assert(fs.metadata(ctx, file), `{file} is gone`)).size, `{file} is not a file`)
end

local INFO_ORDER = {
    "id", "name", "label", "version", "role", "family", "homepage?", "source", "status", "reason", "reported_version",
    "binary_bytes", "binary_sha256", "baseline", "aliases", "embeds",
}

local function resolve_fino(ctx: system.Context, given: Labelled, baseline: string?): (types.RuntimeInfo, types.Runtime?)
    local binary = system.absolute(ctx, given.path)
    local info: types.RuntimeInfo = {
        id = `fino-{given.label}`, name = "Fino", label = given.label, role = "fino", family = "luau",
        homepage = "https://github.com/joshrotenberg/fino", source = {path = given.path},
    }
    if not system.is_executable(ctx, binary) then
        info.status = "unavailable"
        info.reason = "not an executable file"
        return info, nil
    end
    local printed, problem = version_text(ctx, {binary, "--version"}, {})
    if problem ~= nil then
        info.status = "unavailable"
        info.reason = `--version: {problem}`
        return info, nil
    end
    info.status = "present"
    info.version = given.label
    info.reported_version = text.first_line(printed)
    info.binary_bytes = size_of(ctx, binary)
    info.binary_sha256 = system.sha256_file(ctx, binary)
    info.baseline = given.label == baseline
    return info, {
        id = info.id, name = "Fino", version = given.label, role = "fino", family = "luau", binary = binary,
        command = {"{bin}", "{script}"}, programs = {"fino", "luau"}, env = {}, info = info,
        baseline = given.label == baseline,
    }
end

local function with_root(values: {[string]: string}?, root: string): {[string]: string}
    local result: {[string]: string} = {}
    for name, value in values or {} do
        result[name] = text.fill(value, {root = root})
    end
    return result
end

-- Fetch a pinned runtime and check that it reports the pinned version. Returns
-- the runtime, or nil, why there is none, and whether that was asked for.
local function resolve_pinned(cache: fetch.Cache, manifest: types.Manifest, id: string, info: types.RuntimeInfo): (types.Runtime?, string?, boolean?)
    local ctx, spec = cache.ctx, manifest.runtimes[id]
    local owner = spec.same_binary_as or id
    local owner_spec = manifest.runtimes[owner]
    local asset = owner_spec.asset
    if asset ~= nil then
        info.source = {url = asset.url, sha256 = asset.sha256}
    end
    local binary, problem, left_out = fetch.fetch_runtime(cache, owner, owner_spec)
    if binary == nil or asset == nil then
        return nil, problem, left_out
    end
    local root = fetch.runtime_root(cache.directory, owner, asset)
    local env = with_root(spec.env, root)
    if spec.version_command ~= nil then
        local command: {string} = {}
        for _, part in spec.version_command do
            table.insert(command, text.fill(part, {bin = binary}))
        end
        local printed, failure = version_text(ctx, command, env)
        local expected = spec.version_contains or spec.version
        for _, line in printed:split("\n") do
            if line:find(expected, 1, true) then
                info.reported_version = text.trim(line)
                break
            end
        end
        if info.reported_version == nil then
            return nil, failure or `binary reports "{text.first_line(printed)}", manifest pins "{expected}"`, false
        end
    end
    info.binary_bytes = size_of(ctx, binary)
    info.aliases = with_root(spec.aliases, root)
    return {
        id = id, name = spec.name, version = spec.version, role = spec.role, family = spec.family, binary = binary,
        command = spec.command, programs = spec.programs or {id, spec.family}, env = env, info = info, baseline = false,
    }, nil, nil
end

-- Add the Fino binaries and fetch the pinned runtimes. Returns the ones that
-- can be measured, and a description of all of them. The `status` of one that
-- cannot is `left out` when that was asked for, and `unavailable`, which fails
-- the run, when it was not.
local function resolve(cache: fetch.Cache, manifest: types.Manifest, selection: Selection): ({types.Runtime}, {types.RuntimeInfo})
    local runtimes: {types.Runtime} = {}
    local described: {types.RuntimeInfo} = {}
    local function add(info: types.RuntimeInfo, runtime: types.Runtime?)
        if runtime == nil then
            cache.log(`{info.id} is {info.status}: {info.reason}`)
        end
        table.insert(described, json.ordered(info, INFO_ORDER))
        json.ordered(info.source, if info.role == "fino" then {"path"} else {"url?", "sha256?"})
        if runtime ~= nil then
            table.insert(runtimes, runtime)
        end
    end
    for _, given in selection.fino do
        add(resolve_fino(cache.ctx, given, selection.baseline))
    end
    for _, id in json.keys(manifest.runtimes) do
        local spec = manifest.runtimes[id]
        local info: types.RuntimeInfo = {
            id = id, name = spec.name, version = spec.version, role = spec.role, family = spec.family,
            homepage = spec.homepage, source = {},
        }
        if selection.runtimes ~= nil and not table.find(selection.runtimes, id) then
            info.status, info.reason = "left out", "not named by --runtimes"
            table.insert(described, json.ordered(info, INFO_ORDER))
            json.ordered(info.source, {})
            continue
        end
        local runtime, problem, left_out = resolve_pinned(cache, manifest, id, info)
        info.status = if runtime ~= nil then "present" elseif left_out then "left out" else "unavailable"
        info.reason = problem
        add(info, runtime)
    end
    return runtimes, described
end

-- The columns that should be there and are not: each is a problem of the run.
local function missing(described: {types.RuntimeInfo}): {string}
    local problems: {string} = {}
    for _, info in described do
        if info.status == "unavailable" then
            table.insert(problems, `{info.id}: unavailable: {info.reason}`)
        end
    end
    return problems
end

-- The Fino binaries that are not the file they were when the run started. A
-- build that replaces one during the run would leave a column that mixes two
-- builds; that is a problem, not a result.
local function changed_binaries(ctx: system.Context, runtimes: {types.Runtime}): {string}
    local changed: {string} = {}
    for _, runtime in runtimes do
        local recorded = runtime.info.binary_sha256
        if runtime.role == "fino" and recorded ~= nil then
            local ok, now = system.try(ctx, system.sha256_file, ctx, runtime.binary)
            if not ok or now ~= recorded then
                table.insert(changed, `{runtime.id}: {runtime.info.source.path} changed during the run, so its column`
                    .. " mixes two builds; measure again with a binary that stays put")
            end
        end
    end
    return changed
end

-- Copy the programs into the work directory, with a `.luaurc` that holds the
-- aliases the runtimes need, and return the copy.
local function stage_programs(ctx: system.Context, programs: string, work: string, described: {types.RuntimeInfo}): string
    local stage = `{work}/programs`
    fs.copy_dir(ctx, programs, stage)
    local aliases: {[string]: string} = {}
    for _, info in described do
        for name, target in info.aliases or {} do
            aliases[name] = target
        end
    end
    fs.write(ctx, `{stage}/.luaurc`, json.encode({aliases = aliases}, 2))
    return stage
end

return {
    argv = argv, environment = environment, run = run, find_program = find_program, resolve = resolve,
    missing = missing, changed_binaries = changed_binaries, stage_programs = stage_programs,
}
