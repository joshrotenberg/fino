--!strict
-- Download, verify and unpack the pinned runtimes and data sets.
--
-- Everything fetched is untrusted. A runtime archive is unpacked only after
-- its SHA-256 matches the manifest, an archive with a member that would land
-- outside the target directory is refused, and nothing from an archive is
-- executed except the runtime binary itself (and the one documented `make`
-- for LuaJIT).
--
-- Nothing half-done is left where a later run would use it. Downloads and
-- unpacked trees are built in a temporary directory and renamed into place
-- when complete; the directory is removed when the work ends or is
-- interrupted, and `clean_stale` removes what a killed run left behind. An
-- unpacked tree is used again only if it still has the digest recorded when
-- it was unpacked.
--
-- Use one cache directory from one run at a time.
--
-- The programs `curl`, `tar`, `unzip`, `sha256sum` and `find` do the work on
-- whole archives. Fino has no call that writes a download to a file as it
-- arrives or that reads a tar or zip archive, `@fino/gzip` gives at most 4 MiB
-- and `@fino/hash` takes at most 16 MiB; the archives are larger.
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local json = require("./ordered-json")
local process = require("@fino/process")
local system = require("./system")
local task = require("@fino/task")
local text = require("./text")
local types = require("./types")

local UPSTREAM_BENCH_DIRS = {"bench/tests", "bench/micro_tests", "bench/gc"}
local TEMPORARY = ".fino-" -- the prefix of the directories `fs.temp_dir` makes

-- A server that sends nothing for two minutes has failed.
local CURL = "curl --fail --location --silent --show-error --user-agent fino-scoreboard"
    .. " --connect-timeout 120 --speed-limit 1 --speed-time 120"

-- Where downloads are kept, and how to work on them.
export type Cache = {
    ctx: system.Context,
    directory: string,
    offline: boolean,
    log: (string) -> (),
    protect: ((directory: string) -> ())?, -- hears of each temporary directory
}

-- What upstream's bench tree holds, and how many files were held back.
export type Index = {kept: {string}, held_back: number}

local function basename(file: string): string
    return file:match("([^/]+)/*$") or file
end

local function dirname(file: string): string
    return file:match("^(.*)/[^/]*$") or "."
end

-- Call `body` with a new directory inside `parent`, and remove it afterwards.
local function with_temporary<T>(cache: Cache, parent: string, body: (string) -> T): T
    local result: {T} = {}
    fs.mkdir(cache.ctx, parent, {parents = true})
    task.scope(cache.ctx, function(scope)
        local directory = fs.temp_dir(cache.ctx, scope, parent)
        if cache.protect ~= nil then
            cache.protect(directory)
        end
        table.insert(result, body(directory))
    end)
    return result[1]
end

-- Remove what a killed run left in the cache, and return how many entries.
--
-- That is every temporary directory, and what versions before this one left:
-- `.part-*` downloads, `.partial-*` trees and the luau source archive. Each is
-- removed by name, without being opened.
local function clean_stale(ctx: system.Context, directory: string): number
    local data, runtimes = `{directory}/data`, `{directory}/runtimes`
    local places = {data}
    for _, runtime in if system.is_directory(ctx, runtimes) then fs.list(ctx, runtimes) else {} do
        table.insert(places, `{runtimes}/{runtime.name}`)
        table.insert(places, `{runtimes}/{runtime.name}/download`)
    end
    local removed = 0
    for _, place in places do
        for _, entry in if system.is_directory(ctx, place) then fs.list(ctx, place) else {} do
            local name = entry.name
            if text.starts_with(name, TEMPORARY) or name:find(".part-", 1, true) or name:find(".partial-", 1, true)
                or name:find("%.part$") or (place == data and text.starts_with(name, "luau-source.tar.gz")) then
                system.remove(ctx, `{place}/{name}`)
                removed += 1
            end
        end
    end
    return removed
end

local function mismatch(url: string, wanted: string, found: string): string
    return `SHA-256 mismatch for {url}: manifest pins {wanted}, download is {found}`
end

local function not_cached(url: string): string
    return `not in the cache and --offline was given: {url}`
end

local function download_failed(url: string, message: string): string
    return `download failed: {url}: {text.excerpt(message, 300)}`
end

-- Leave a file at `target` whose SHA-256 is `sha256`, or return why not.
local function download(cache: Cache, url: string, target: string, sha256: string): string?
    local ctx = cache.ctx
    local cached = if system.exists(ctx, target) then system.sha256_file(ctx, target) else nil
    if cached == sha256 then
        return nil
    elseif cache.offline then
        return if cached then `{mismatch(url, sha256, cached)}, from the cache` else not_cached(url)
    end
    cache.log(`fetch {url}`)
    return with_temporary(cache, dirname(target), function(directory): string?
        local partial = `{directory}/{basename(target)}`
        local run = process.shell(ctx, `exec {CURL} --output "$2" -- "$1"`, {url, partial})
        if not run.success or not system.exists(ctx, partial) then
            return download_failed(url, run.stderr or "")
        end
        local found = system.sha256_file(ctx, partial)
        if found ~= sha256 then
            return mismatch(url, sha256, found)
        end
        fs.move_file(ctx, partial, target, {overwrite = true})
        return nil
    end)
end

-- --------------------------------------------------------------------------
-- Archives

-- True when a member with this name lands inside the target directory.
local function is_safe_relative(name: string): boolean
    if name == "" or text.starts_with(name, "/") then
        return false
    end
    for _, part in name:split("/") do
        if part == ".." then
            return false
        end
    end
    return true
end

type Entry = {kind: string, executable: boolean, path: string, target: string}

-- Every file and symbolic link under `root`, ordered by path component.
local function tree_entries(ctx: system.Context, root: string): {Entry}
    local listing = system.capture(ctx, {"find", root, "-mindepth", "1", "!", "-type", "d",
        "-printf", "%y\\0%m\\0%P\\0%l\\0"})
    local fields = listing:split("\0")
    local entries: {Entry} = {}
    for at = 1, #fields - 4, 4 do
        local mode = assert(tonumber(fields[at + 1], 8))
        table.insert(entries, {
            kind = fields[at], executable = bit32.btest(mode, 0b001_000_000), path = fields[at + 2], target = fields[at + 3],
        })
    end
    -- "a/b" sorts before "a-b": a component ends before any character of a name.
    local function by_component(entry: Entry): string
        return (entry.path:gsub("/", "\0"))
    end
    table.sort(entries, function(left: Entry, right: Entry)
        return by_component(left) < by_component(right)
    end)
    return entries
end

-- What makes an unpacked tree unsafe to use: anything but files, directories
-- and links that stay inside it. A link is read twice: as its text says, which
-- also holds after the tree is renamed, and as the system follows it, because
-- its text can lead through another link.
local function tree_problem(ctx: system.Context, root: string): string?
    local links: {string} = {}
    for _, entry in tree_entries(ctx, root) do
        if entry.kind == "l" then
            local depth = select(2, entry.path:gsub("/", ""))
            local inside = not text.starts_with(entry.target, "/")
            for _, part in entry.target:split("/") do
                depth += if part == ".." then -1 elseif part == "." or part == "" then 0 else 1
                inside = inside and depth >= 0
            end
            if not inside then
                return `refusing the link {entry.path} to {entry.target}`
            end
            table.insert(links, entry.path)
        elseif entry.kind ~= "f" then
            return `refusing the special file {entry.path}`
        end
    end
    local home = text.trim(system.capture(ctx, {"realpath", "--", root}))
    local followed = system.capture(ctx, {"sh", "-c", 'cd "$1" && xargs -0 -r realpath -m -z --', "sh", root},
        table.concat(links, "\0")):split("\0")
    for index, link in links do
        if followed[index] ~= home and not text.starts_with(followed[index] or "", `{home}/`) then
            return `refusing the link {link}: it leads out of the archive`
        end
    end
    return nil
end

-- Unpack a verified archive into `target`, which must not exist yet, or return
-- why it was refused.
local function unpack(ctx: system.Context, archive: string, kind: string, target: string): string?
    local list: {string}, extract: {string}
    if kind == "zip" then
        list = {"unzip", "-Z1", archive}
        extract = {"unzip", "-q", "-o", archive, "-d", target}
    elseif kind == "tar" then
        list = {"tar", "--quoting-style=literal", "-tf", archive}
        extract = {"tar", "--no-same-owner", "--no-same-permissions", "-xf", archive, "-C", target}
    else
        return `{basename(archive)}: unknown archive kind {kind}`
    end
    for name in system.capture(ctx, list):gmatch("[^\n]+") do
        if not is_safe_relative(name) then
            return `{basename(archive)}: refusing member {name}`
        end
    end
    fs.mkdir(ctx, target, {parents = true})
    system.capture(ctx, extract)
    local problem = tree_problem(ctx, target)
    return if problem then `{basename(archive)}: {problem}` else nil
end

-- --------------------------------------------------------------------------
-- Unpacked trees: built aside, renamed into place, checked on every use

-- One SHA-256 over every file under `root`: its path, whether it is
-- executable, and its contents (for a symbolic link, its target).
local function tree_digest(ctx: system.Context, root: string): string
    local sums = process.shell(ctx, 'cd "$1" && find . -type f -print0 | xargs -0 -r sha256sum -z --', {root},
        {max_output = 16 * 1024 * 1024})
    assert(sums.success, sums.stderr)
    local digests: {[string]: string} = {}
    for line in (sums.stdout or ""):gmatch("[^%z]+") do
        local digest, file = line:match("^(%x+)  %./(.*)$")
        digests[assert(file)] = assert(digest)
    end
    local lines: {string} = {}
    for _, entry in tree_entries(ctx, root) do
        if entry.kind == "l" then
            table.insert(lines, `link {entry.path} -> {entry.target}\n`)
        else
            table.insert(lines, `file {if entry.executable then "x" else "-"} {entry.path} {digests[entry.path]}\n`)
        end
    end
    return hash.sha256(table.concat(lines))
end

local function seal_path(tree: string): string
    return `{tree}.tree-sha256`
end

-- Move a finished tree into place and record its digest beside it. The record
-- is written last, so a tree without one is known to be unfinished.
local function publish_tree(ctx: system.Context, partial: string, tree: string)
    local digest = tree_digest(ctx, partial)
    system.remove(ctx, seal_path(tree))
    system.remove(ctx, tree)
    system.capture(ctx, {"mv", "-T", "--", partial, tree}) -- `fs.move_file` moves no directory
    fs.write(ctx, seal_path(tree), digest .. "\n")
end

-- True when `tree` still has the digest recorded when it was unpacked.
--
-- This catches an unpack that was cut short and files that changed since. It
-- is not a defence against someone who can write to the cache: they can
-- rewrite the record too.
local function tree_intact(ctx: system.Context, tree: string): boolean
    local recorded = system.read_if_present(ctx, seal_path(tree))
    return recorded ~= nil and system.is_directory(ctx, tree) and tree_digest(ctx, tree) == text.trim(recorded)
end

-- The directory a runtime's verified archive is unpacked in.
local function runtime_root(directory: string, id: string, asset: types.Asset): string
    return `{directory}/runtimes/{id}/{asset.sha256:sub(1, 16)}`
end

-- Build a runtime that is published as source, or return why it failed.
local function build(cache: Cache, id: string, command: {string}, directory: string, log_file: string): string?
    local ctx = cache.ctx
    local argv: {string} = {}
    for _, part in command do
        table.insert(argv, text.fill(part, {dir = directory, jobs = tostring(system.cores(ctx))}))
    end
    if system.which(ctx, argv[1]) == nil then
        return `needs \`{argv[1]}\` to build from source, and it is not installed`
    end
    cache.log(`build {id}: {table.concat(argv, " ")}`)
    local run = process.shell(ctx, 'exec "$@" 2>&1', argv, {max_output = 16 * 1024 * 1024})
    if not run.success then
        fs.write(ctx, log_file, run.stdout or "")
        return `build failed (exit {run.status}); log in {log_file}`
    end
    return nil
end

-- Return the path of a verified runtime binary, downloading it when needed, or
-- nil, the reason it cannot be had, and whether that was asked for: the
-- manifest says there is none, or `--offline` was given and the cache has
-- nothing of it.
local function fetch_runtime(cache: Cache, id: string, spec: types.RuntimeSpec): (string?, string?, boolean?)
    local ctx, asset = cache.ctx, spec.asset
    if spec.unavailable ~= nil or asset == nil then
        return nil, spec.unavailable or "the manifest has no asset", true
    end
    local home = `{cache.directory}/runtimes/{id}`
    local archive = `{home}/download/{basename(asset.url)}`
    local tree = runtime_root(cache.directory, id, asset)
    local binary = `{tree}/{asset.binary}`
    if system.exists(ctx, binary) and tree_intact(ctx, tree) then
        return binary, nil, nil
    end
    if system.exists(ctx, tree) then
        cache.log(`{id}: the unpacked tree has no matching digest record; unpacking the archive again`)
    elseif cache.offline and not system.exists(ctx, archive) then
        return nil, not_cached(asset.url), true
    end
    local problem = download(cache, asset.url, archive, asset.sha256) or with_temporary(cache, home, function(directory): string?
        local partial = `{directory}/tree`
        local built = `{partial}/{asset.binary}`
        local refused = unpack(ctx, archive, asset.archive, partial)
        if refused == nil and asset.build ~= nil then
            refused = build(cache, id, asset.build, partial, `{home}/build.log`)
        end
        if refused ~= nil then
            return refused
        elseif not system.exists(ctx, built) then
            return `archive has no {asset.binary}`
        end
        system.capture(ctx, {"chmod", "755", "--", built})
        publish_tree(ctx, partial, tree)
        return nil
    end)
    if problem ~= nil then
        return nil, problem, false
    end
    return binary, nil, nil
end

-- Return the path of a verified data file, or nil and the reason.
local function fetch_data(cache: Cache, name: string, spec: types.DataSpec): (string?, string?)
    local target = `{cache.directory}/data/{name}`
    local problem = download(cache, spec.url, target, spec.sha256)
    if problem ~= nil then
        return nil, problem
    end
    return target, nil
end

-- --------------------------------------------------------------------------
-- Upstream Luau bench programs, minus the held-back ones

-- True for an upstream file the scoreboard must skip without reading.
local function held_back(file: string, rule: types.HeldBackRule): boolean
    return assert(tonumber(hash.sha256(rule.prefix .. file):sub(1, 2), 16)) < rule.threshold
end

-- Sort the members of a luau source archive, from the listing of `tar -tv`.
-- Returns the bench files that may be unpacked, without the leading
-- `luau-<tag>/`, and the name of each in the archive; and how many are held
-- back. The rule looks at names only.
local function select_members(listing: string, rule: types.HeldBackRule): (Index, {string})
    local members: {[string]: string} = {}
    local index: Index = {kept = {}, held_back = 0}
    for line in listing:gmatch("[^\n]+") do
        -- A regular file: mode, owner, size, date, time, name.
        local member = line:match("^%-%S*%s+%S+%s+%d+%s+%S+%s+%S+ (.+)$")
        local file = (member or ""):match("^[^/]+/(bench/.+)$")
        if member == nil or file == nil or not is_safe_relative(file) or members[file] ~= nil then
            continue
        elseif held_back(file, rule) then
            index.held_back += 1
        else
            members[file] = member
            table.insert(index.kept, file)
        end
    end
    table.sort(index.kept)
    local names: {string} = {}
    for _, file in index.kept do
        table.insert(names, members[file])
    end
    return index, names
end

-- Pass an archive through `tar` while it downloads, and return the SHA-256 of
-- all its bytes. `tee` gives one copy to `tar` and one to `sha256sum`; the
-- archive is never stored. Returns a problem when the download failed or the
-- digest is not the pinned one.
local function stream_archive(cache: Cache, spec: types.DataSpec, tar: string, args: {string}): string?
    local source = `\{ {CURL} -- "$1" | tee -p /dev/fd/3 | {tar}; } 3>&1 | sha256sum`
    local run = process.shell(cache.ctx, source, {spec.url, table.unpack(args)}, {env = {LC_ALL = "C"}})
    local found = (run.stdout or ""):match("^%x+") or "unknown"
    local broken = (run.stderr or ""):match("curl: [^\n]*")
    if broken ~= nil then
        return download_failed(spec.url, broken)
    elseif found ~= spec.sha256 then
        return mismatch(spec.url, spec.sha256, found)
    elseif (run.stderr or "") ~= "" then
        return `cannot unpack {spec.url}: {text.excerpt(run.stderr or "", 300)}`
    end
    return nil
end

-- Return the directory of upstream's bench programs, minus the held-back ones,
-- and its index; or nil and the reason.
--
-- The source archive is filtered while it downloads: it is never written to
-- disk, whole or in part, and neither is any held-back file. It is streamed
-- twice. The first pass only lists the members, so that the held-back rule can
-- pick by name; the second unpacks the ones it left, and `tar` passes over the
-- others. No byte of a held-back file reaches this code. The files are written
-- to a temporary directory, which becomes the tree only when both passes had
-- the pinned digest. Nothing reads it before then.
local function fetch_upstream_bench(cache: Cache, spec: types.DataSpec, rule: types.HeldBackRule): (string?, Index?, string?)
    local ctx = cache.ctx
    local tree = `{cache.directory}/data/luau-bench-{spec.sha256:sub(1, 16)}`
    local index_path = `{tree}/index.json`
    if system.exists(ctx, index_path) and tree_intact(ctx, tree) then
        return tree, json.decode(fs.read(ctx, index_path)), nil
    elseif cache.offline then
        return nil, nil, not_cached(spec.url)
    elseif system.exists(ctx, tree) then
        cache.log("luau-bench: the unpacked tree has no matching digest record; fetching it again")
    end
    cache.log(`fetch {spec.url} (filtered while it streams)`)
    local index: Index? = nil
    local problem = with_temporary(cache, dirname(tree), function(directory): string?
        local partial, listing, wanted = `{directory}/tree`, `{directory}/members`, `{directory}/wanted`
        local listed = stream_archive(cache, spec, 'tar --quoting-style=literal -tvzf - >"$2"', {listing})
        if listed ~= nil then
            return listed
        end
        local found, members = select_members(fs.read(ctx, listing), rule)
        fs.write(ctx, wanted, table.concat(members, "\n") .. "\n")
        fs.mkdir(ctx, partial)
        local unpacked = stream_archive(cache, spec, 'tar -xzf - -C "$2" --strip-components=1 --no-same-owner'
            .. ' --no-same-permissions --no-recursion --verbatim-files-from --no-unquote --files-from="$3"',
            {partial, wanted})
        if unpacked ~= nil then
            return unpacked
        end
        json.array(found.kept)
        fs.write(ctx, `{partial}/index.json`, json.encode(json.ordered(found, {"kept", "held_back"}), 1))
        publish_tree(ctx, partial, tree)
        index = found
        return nil
    end)
    if problem ~= nil then
        return nil, nil, problem
    end
    return tree, index, nil
end

return {
    UPSTREAM_BENCH_DIRS = UPSTREAM_BENCH_DIRS, clean_stale = clean_stale, download = download, unpack = unpack,
    tree_problem = tree_problem,
    tree_digest = tree_digest, publish_tree = publish_tree, tree_intact = tree_intact, runtime_root = runtime_root,
    fetch_runtime = fetch_runtime, fetch_data = fetch_data, held_back = held_back, select_members = select_members,
    fetch_upstream_bench = fetch_upstream_bench,
}
