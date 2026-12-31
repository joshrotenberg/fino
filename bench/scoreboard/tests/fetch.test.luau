--!strict
-- The fetch step: the held-back filter, interruption and the cache. No test
-- needs the network: the downloads are `file:` URLs of small archives.
local fetch = require("../lib/fetch")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local json = require("../lib/ordered-json")
local process = require("@fino/process")
local support = require("./support")
local system = require("../lib/system")
local task = require("@fino/task")
local test = require("@fino/test")
local types = require("../lib/types")

local RULE: types.HeldBackRule = {prefix = "fino-held-back-v1:", threshold = 0x33}

local function cache_in(ctx: system.Context, directory: string): fetch.Cache
    return {ctx = ctx, directory = directory, offline = false, log = function() end}
end

local function programs(): {string}
    local names: {string} = {}
    for index = 1, 60 do
        table.insert(names, `bench/tests/program{index}.lua`)
    end
    return names
end

-- The names the rule holds back, sorted, and the others.
local function divided(names: {string}): ({string}, {string})
    local held: {string}, kept: {string} = {}, {}
    for _, name in names do
        table.insert(if fetch.held_back(name, RULE) then held else kept, name)
    end
    table.sort(held)
    table.sort(kept)
    assert(#held > 0, "the sample needs at least one held-back name")
    return held, kept
end

-- Write `luau-0.748/<name>` files into an archive and describe it as the
-- manifest would.
local function archive(ctx: system.Context, directory: string, names: {string}): types.DataSpec
    for _, name in names do
        local file = `{directory}/luau-0.748/{name}`
        fs.mkdir(ctx, assert(file:match("^(.*)/")), {parents = true})
        fs.write(ctx, file, `contents of {name}`)
    end
    system.capture(ctx, {"tar", "-czf", `{directory}/luau.tar.gz`, "-C", directory, "luau-0.748"})
    return {url = `file://{directory}/luau.tar.gz`, sha256 = system.sha256_file(ctx, `{directory}/luau.tar.gz`)}
end

local function files_under(ctx: system.Context, directory: string): {string}
    local names: {string} = {}
    for name in system.capture(ctx, {"find", directory, "-type", "f", "-printf", "%P\\n"}):gmatch("[^\n]+") do
        table.insert(names, name)
    end
    table.sort(names)
    return names
end

-- Start a shell that runs beside the test. (`process.run` stops everything
-- else in this script until its command ends, so a task cannot do it.)
local function beside(ctx: system.Context, scope: task.Scope, source: string, directory: string)
    process.spawn_shell(ctx, scope, `cd "$1" || exit\n{source}`, {directory}).close_stdin()
end

-- Start a fetch that gets the first bytes of an archive and then nothing more,
-- interrupt it as Ctrl-C does, and check that the cache is empty.
local function interrupt(ctx: system.Context, what: string)
    support.with_directory(ctx, function(directory)
        archive(ctx, directory, programs())
        system.capture(ctx, {"mkfifo", `{directory}/pipe`})
        task.scope(ctx, function(scope)
            beside(ctx, scope, "{ head -c 1000 luau.tar.gz; exec sleep 60; } >pipe", directory)
            local child = process.spawn(ctx, scope, {system.own_binary(ctx), `{support.HERE}/tests/slow_fetch.luau`, what,
                `file://{directory}/pipe`, `{directory}/cache`})
            child.close_stdin()
            local waited = 0
            repeat
                waited += scope.wait(0.05)
            until waited > 20 or (system.is_directory(ctx, `{directory}/cache/data`)
                and #fs.list(ctx, `{directory}/cache/data`) > 0)
            assert(waited <= 20, "the fetch did not start")
            scope.wait(0.3)
            child.signal("INT")
            test.equal(child.wait().status, 130)
            scope.cancel()
        end)
        test.equal(#fs.list(ctx, `{directory}/cache/data`), 0)
    end)
end

return {
    ["the held-back rule is the first byte of a digest of the path"] = function()
        for _, name in {"bench/tests/a.lua", "bench/gc/b.lua", "bench/tests/program7.lua"} do
            local first = assert(tonumber(hash.sha256("fino-held-back-v1:" .. name):sub(1, 2), 16))
            test.equal(fetch.held_back(name, RULE), first < 0x33)
        end
        test.equal(fetch.held_back("bench/a", {prefix = "", threshold = 0}), false)
        test.equal(fetch.held_back("bench/a", {prefix = "", threshold = 256}), true)
    end,

    -- The digests were computed with another tool. A rule that is changed in the
    -- manifest or in the code gives another answer for one of these names.
    ["the shipped rule holds back what it always did"] = function(ctx)
        local rule = support.read_json(ctx, "manifest.json").held_back
        test.equal(rule.prefix, RULE.prefix)
        test.equal(rule.threshold, RULE.threshold)
        test.equal(fetch.held_back("bench/tests/sample42.lua", rule), true) -- the first byte is 0x32
        test.equal(fetch.held_back("bench/tests/sample82.lua", rule), false) -- 0x33
        test.equal(fetch.held_back("bench/tests/sample326.lua", rule), false) -- 0xff
        local readme = support.read(ctx, "README.md")
        support.contains(readme, `sha256("{rule.prefix}" + path)`)
        support.contains(readme, "below `0x33`")
    end,

    ["the filter picks members by name"] = function()
        local names = programs()
        local held, kept = divided(names)
        local lines = {
            "-rw-rw-r-- root/root 5 2024-01-01 00:00 luau-0.748/README.md",
            "drwxrwxr-x root/root 0 2024-01-01 00:00 luau-0.748/bench/",
            "lrwxrwxrwx root/root 0 2024-01-01 00:00 luau-0.748/bench/link -> /etc/passwd",
            "-rw-rw-r-- root/root 5 2024-01-01 00:00 luau-0.748/bench/../../outside",
        }
        for _, name in names do
            table.insert(lines, `-rw-rw-r-- root/root 5 2024-01-01 00:00 luau-0.748/{name}`)
        end
        local index, members = fetch.select_members(table.concat(lines, "\n"), RULE)
        test.equal(index.held_back, #held)
        test.equal(index.kept, kept)
        test.equal(#members, #kept)
        test.equal(members[1], "luau-0.748/" .. kept[1])
    end,

    ["the archive and the held-back files are never stored"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local names = programs()
            local held, kept = divided(names)
            local spec = archive(ctx, directory, {"README.md", "VM/src/lvm.cpp", table.unpack(names)})
            local real_url = spec.url
            local cache = cache_in(ctx, `{directory}/cache`)
            fs.mkdir(ctx, cache.directory)
            system.capture(ctx, {"mkfifo", `{directory}/pipe`})
            local tree: string?, index: fetch.Index? = nil, nil
            -- Each of the two passes gets the archive slowly, in two halves,
            -- while a shell writes down what is on the disk.
            spec.url = `file://{directory}/pipe`
            task.scope(ctx, function(scope)
                local send = "{ head -c 700 luau.tar.gz; sleep 0.4; tail -c +701 luau.tar.gz; } >pipe"
                local first_pass_is_over = "until ls cache/data/.fino-*/wanted >/dev/null 2>&1; do sleep 0.01; done"
                beside(ctx, scope, table.concat({send, first_pass_is_over, send}, "\n"), directory)
                beside(ctx, scope, "while :; do find cache -type f; sleep 0.01; done >seen 2>/dev/null", directory)
                local problem: string?
                tree, index, problem = fetch.fetch_upstream_bench(cache, spec, RULE)
                test.equal(problem, nil)
                -- On a busy machine, the shell's last look can be from before
                -- the unpacking. The tree stays, so its next look finds it.
                for _ = 1, 1000 do
                    if fs.read(ctx, `{directory}/seen`):find(kept[1], 1, true) then
                        break
                    end
                    scope.wait(0.01)
                end
                scope.cancel()
            end)
            assert(tree ~= nil and index ~= nil, "nothing was fetched")
            test.equal(index.held_back, #held)
            test.equal(index.kept, kept)
            local expected = table.clone(kept)
            table.insert(expected, "index.json")
            table.sort(expected)
            test.equal(files_under(ctx, tree), expected)
            test.equal(fs.read(ctx, `{tree}/{kept[1]}`), `contents of {kept[1]}`)
            test.equal(fetch.tree_intact(ctx, tree), true)
            local name = assert(tree:match("[^/]+$"))
            test.equal(support.names_in(ctx, `{cache.directory}/data`), {name, `{name}.tree-sha256`})
            local seen = fs.read(ctx, `{directory}/seen`)
            support.contains(seen, kept[1]) -- the shell did look at the unpacked files
            support.lacks(seen, ".gz")
            for _, hidden in held do
                support.lacks(seen, hidden)
            end
            -- The tree is in the cache now, so nothing is read again.
            fs.remove_file(ctx, `{directory}/pipe`)
            fs.remove_file(ctx, (real_url:gsub("^file://", "")))
            cache.offline = true
            local again, same = fetch.fetch_upstream_bench(cache, spec, RULE)
            test.equal(again, tree)
            test.equal(same, index)
        end)
    end,

    ["the wrong digest leaves nothing"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local spec = archive(ctx, directory, {"bench/tests/a.lua", "bench/tests/b.lua"})
            local cache = cache_in(ctx, `{directory}/cache`)
            spec.sha256 = ("0"):rep(64)
            local tree, _, problem = fetch.fetch_upstream_bench(cache, spec, RULE)
            test.equal(tree, nil)
            support.contains(problem, "SHA-256 mismatch")
            support.contains(fetch.download(cache, spec.url, `{cache.directory}/data/x.gz`, spec.sha256), "SHA-256 mismatch")
            test.equal(#fs.list(ctx, `{cache.directory}/data`), 0)
        end)
    end,

    ["a missing file is a failed download"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local cache = cache_in(ctx, directory)
            local spec: types.DataSpec = {url = `file://{directory}/none.tar.gz`, sha256 = ("0"):rep(64)}
            support.contains(fetch.download(cache, spec.url, `{directory}/data/x`, spec.sha256), "download failed")
            support.contains(select(3, fetch.fetch_upstream_bench(cache, spec, RULE)) :: any, "download failed")
            cache.offline = true
            support.contains(fetch.download(cache, spec.url, `{directory}/data/x`, spec.sha256), "not in the cache")
            test.equal(#fs.list(ctx, `{directory}/data`), 0)
        end)
    end,

    ["an interrupted fetch leaves nothing"] = function(ctx)
        interrupt(ctx, "bench")
    end,

    ["an interrupted download leaves no partial file"] = function(ctx)
        interrupt(ctx, "file")
    end,

    ["a download is verified and kept"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local cache = cache_in(ctx, `{directory}/cache`)
            fs.write(ctx, `{directory}/data.json`, "[1]")
            local spec: types.DataSpec = {url = `file://{directory}/data.json`, sha256 = hash.sha256("[1]")}
            local file, problem = fetch.fetch_data(cache, "data.json", spec)
            test.equal(problem, nil)
            test.equal(fs.read(ctx, assert(file)), "[1]")
            fs.remove_file(ctx, `{directory}/data.json`)
            test.equal((fetch.fetch_data(cache, "data.json", spec)), file)
            fs.write(ctx, assert(file), "[2]") -- a file that changed is fetched again
            support.contains(select(2, fetch.fetch_data(cache, "data.json", spec)) :: any, "download failed")
        end)
    end,

    ["the tree digest notices a change"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local partial, tree = `{directory}/partial`, `{directory}/tree`
            fs.mkdir(ctx, `{partial}/bin`, {parents = true})
            fs.write(ctx, `{partial}/bin/tool`, "one")
            test.equal(fetch.tree_intact(ctx, partial), false) -- no record yet
            fetch.publish_tree(ctx, partial, tree)
            test.equal(system.exists(ctx, partial), false)
            test.equal(fetch.tree_intact(ctx, tree), true)
            fs.write(ctx, `{tree}/bin/tool`, "two")
            test.equal(fetch.tree_intact(ctx, tree), false)
            fs.write(ctx, `{tree}/bin/tool`, "one")
            test.equal(fetch.tree_intact(ctx, tree), true)
            system.capture(ctx, {"chmod", "755", `{tree}/bin/tool`})
            test.equal(fetch.tree_intact(ctx, tree), false)
            system.capture(ctx, {"chmod", "644", `{tree}/bin/tool`})
            fs.write(ctx, `{tree}/bin/extra`, "")
            test.equal(fetch.tree_intact(ctx, tree), false)
        end)
    end,

    ["an archive that reaches outside its directory is refused"] = function(ctx)
        support.with_directory(ctx, function(directory)
            fs.mkdir(ctx, `{directory}/in/inner`, {parents = true})
            fs.write(ctx, `{directory}/in/file`, "x")
            system.capture(ctx, {"tar", "-cf", `{directory}/up.tar`, "-C", `{directory}/in/inner`, "-P", "../file"})
            support.contains(fetch.unpack(ctx, `{directory}/up.tar`, "tar", `{directory}/a`), "refusing member ../file")
            system.capture(ctx, {"tar", "-cf", `{directory}/good.tar`, "-C", `{directory}/in`, "file"})
            test.equal(fetch.unpack(ctx, `{directory}/good.tar`, "tar", `{directory}/c`), nil)
            test.equal(fs.read(ctx, `{directory}/c/file`), "x")
        end)
    end,

    ["a tree with a link that leaves it, or a special file, is refused"] = function(ctx)
        support.with_directory(ctx, function(directory)
            fs.mkdir(ctx, `{directory}/tree/lib`, {parents = true})
            fs.write(ctx, `{directory}/tree/tool`, "x")
            fs.symlink(ctx, "../tool", `{directory}/tree/lib/tool`)
            fs.symlink(ctx, "./lib/../tool", `{directory}/tree/same`)
            test.equal(fetch.tree_problem(ctx, `{directory}/tree`), nil)
            for _, target in {"../../outside", "/etc/passwd", "x/../../.."} do
                fs.symlink(ctx, target, `{directory}/tree/lib/bad`)
                support.contains(fetch.tree_problem(ctx, `{directory}/tree`), `refusing the link lib/bad to {target}`)
                fs.remove_file(ctx, `{directory}/tree/lib/bad`)
            end
            -- Each text alone stays inside; followed through the first link, the second does not.
            fs.mkdir(ctx, `{directory}/tree/d`)
            fs.symlink(ctx, "..", `{directory}/tree/d/e`)
            test.equal(fetch.tree_problem(ctx, `{directory}/tree`), nil)
            fs.symlink(ctx, "d/e/..", `{directory}/tree/out`)
            support.contains(fetch.tree_problem(ctx, `{directory}/tree`), "refusing the link out: it leads out")
            fs.remove_file(ctx, `{directory}/tree/out`)
            system.capture(ctx, {"mkfifo", `{directory}/tree/pipe`})
            support.contains(fetch.tree_problem(ctx, `{directory}/tree`), "refusing the special file pipe")
        end)
    end,

    ["clean_stale removes leftovers only"] = function(ctx)
        support.with_directory(ctx, function(cache)
            fs.mkdir(ctx, `{cache}/data/.fino-ab12`, {parents = true})
            fs.mkdir(ctx, `{cache}/runtimes/lune/download`, {parents = true})
            fs.mkdir(ctx, `{cache}/runtimes/lune/0123.partial-77`)
            local keep = {`{cache}/data/canada.json`, `{cache}/runtimes/lune/download/lune.zip`}
            local stale = {
                `{cache}/data/luau-source.tar.gz`, `{cache}/data/luau-source.tar.gz.part`,
                `{cache}/data/twitter.json.part-12`, `{cache}/runtimes/lune/download/lune.zip.part-9`,
            }
            for _, files in {keep, stale} do
                for _, file in files do
                    fs.write(ctx, file, "x")
                end
            end
            test.equal(fetch.clean_stale(ctx, cache), #stale + 2)
            test.equal(files_under(ctx, cache), {"data/canada.json", "runtimes/lune/download/lune.zip"})
            test.equal(system.exists(ctx, `{cache}/runtimes/lune/0123.partial-77`), false)
            test.equal(fetch.clean_stale(ctx, `{cache}/nowhere`), 0)
        end)
    end,

    ["a runtime from the cache is used only while it is intact"] = function(ctx)
        support.with_directory(ctx, function(directory)
            fs.mkdir(ctx, `{directory}/source/bin`, {parents = true})
            fs.write(ctx, `{directory}/source/bin/tool`, "#!/bin/sh\necho tool 1.0\n")
            system.capture(ctx, {"tar", "-czf", `{directory}/tool.tar.gz`, "-C", `{directory}/source`, "bin"})
            local spec: types.RuntimeSpec = {
                name = "Tool", version = "1.0", role = "contender", family = "luau", command = {"{bin}"},
                asset = {url = `file://{directory}/tool.tar.gz`, sha256 = system.sha256_file(ctx, `{directory}/tool.tar.gz`),
                    archive = "tar", binary = "bin/tool"},
            }
            local cache = cache_in(ctx, `{directory}/cache`)
            local binary, problem = fetch.fetch_runtime(cache, "tool", spec)
            test.equal(problem, nil)
            test.equal(system.capture(ctx, {assert(binary)}), "tool 1.0\n")
            cache.offline = true
            fs.write(ctx, assert(binary), "#!/bin/sh\necho changed\n") -- the archive is unpacked again
            test.equal((fetch.fetch_runtime(cache, "tool", spec)), binary)
            test.equal(system.capture(ctx, {assert(binary)}), "tool 1.0\n")
            -- With --offline a runtime the cache does not have is left out. One it has with other bytes is not.
            local _, reason, left_out = fetch.fetch_runtime(cache, "other", spec)
            support.contains(reason, "not in the cache and --offline was given")
            test.equal(left_out, true)
            local pinned = assert(spec.asset)
            pinned.sha256 = ("0"):rep(64)
            _, reason, left_out = fetch.fetch_runtime(cache, "tool", spec)
            support.contains(reason, "SHA-256 mismatch")
            test.equal(left_out, false)
            spec.unavailable = "no build for this platform"
            _, reason, left_out = fetch.fetch_runtime(cache, "tool", spec)
            test.equal(reason, "no build for this platform")
            test.equal(left_out, true)
            test.equal(json.encode(support.names_in(ctx, `{cache.directory}/runtimes/tool`), 0):find(".fino", 1, true), nil)
        end)
    end,
}
