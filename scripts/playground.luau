--!strict
-- Build and check the browser playground. CONTRIBUTING.md lists what it needs.
-- Usage: fino scripts/playground.luau build | notices | samples | install SITE
--   build         compile the module into target/playground/dist
--   notices       check the third-party notices against the built module
--   samples       run the samples of the documentation in it, and list the
--                 ones that work in target/playground/site.json for the site
--   install SITE  copy the module into a built site
-- Run it from the repository root.
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local samples = require("./doc-samples")
local task = require("@fino/task")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

type Result = {status: number, stdout: string, stderr: string}
type Sample = {
    page: string,
    line: number,
    body: string,
    before: string,
    after: string,
    path: string,
    args: {string},
    files: {[string]: string},
    -- What the run printed, for the browser test.
    result: Result?,
}
type Trial = {sample: Sample, status: number, stdout: string?, stderr: string?}

local TARGET = "wasm32-unknown-emscripten"
local OUT = "target/playground"
local DIST = OUT .. "/dist"
local WEB = "crates/fino-playground/web"
-- The checks need these. The site does not.
local ONLY_TESTS: {[string]: boolean} = {["cli.mjs"] = true, ["browser-test.mjs"] = true}
-- The directory that the pages show in error messages, also in `worker.mjs`.
local SHOWN = "/home/ada/demo"
local AT_ONCE = 4
-- Text of the errors for what the playground does not have.
local MISSING = {
    "is not available in the playground", "is not part of this build of Fino",
    "requires a filesystem grant", "requires a process grant",
}
-- How many samples of a page give another result here for a known reason.
local DIFFERENT: {[string]: number} = {
    -- The number of a system error.
    ["guide/errors.md"] = 1,
    -- A file that an earlier sample of the page made.
    ["guide/files.md"] = 2,
}
local BUILT = `target/{TARGET}/release`
-- The parts of each library in the module, for the notices.
local LINK_MAP = `{BUILT}/fino_playground.map`
local NOTICES = "THIRD-PARTY-NOTICES.txt"

--- Gives the lock file of the crate the version that `fino` has now. A release
--- changes it, and `--locked` refuses an old one. Nothing else is changed, so
--- `--locked` still refuses every other difference.
local function update_own_version()
    local path = "crates/fino-playground/Cargo.lock"
    local manifest: any = toml.decode(fs.read(ctx, "crates/fino/Cargo.toml"))
    local version: string = manifest.package.version
    local lock = fs.read(ctx, path)
    local updated, count = string.gsub(lock, '(\nname = "fino"\nversion = )"[^"\n]*"', function(start: string): string
        return `{start}"{version}"`
    end)
    if count ~= 1 then
        process.exit(ctx, 1, `{path}: expected one package named fino, found {count}`)
    end
    if updated ~= lock then
        fs.write(ctx, path, updated)
        io.write_line(ctx, `{path}: the version of fino is now {version}`)
    end
end

local function build()
    update_own_version()
    local result = process.run(ctx, {
        "cargo", "rustc", "--locked", "--release", "--manifest-path", "crates/fino-playground/Cargo.toml",
        "--target-dir", "target", "--target", TARGET,
        -- The linker runs in the directory of the crate.
        "--", "-C", `link-arg=-Wl,-Map=../../{LINK_MAP}`,
    }, {stdout = "inherit", stderr = "inherit"})
    if not result.success then
        process.exit(ctx, 1, "the build failed")
    end
    if fs.metadata(ctx, DIST) then
        fs.rmdir(ctx, DIST, {recursive = true})
    end
    fs.mkdir(ctx, DIST, {parents = true})
    fs.copy_file(ctx, `{BUILT}/fino-playground.js`, `{DIST}/fino-playground.js`)
    fs.copy_file(ctx, `{BUILT}/fino_playground.wasm`, `{DIST}/fino_playground.wasm`)
    for _, entry in fs.list(ctx, WEB) do
        fs.copy_file(ctx, `{WEB}/{entry.name}`, `{DIST}/{entry.name}`)
    end
end

--- Generates the notices again from the lock file, the link map and the SDK, and
--- compares them with the text that the site serves.
local function check_notices()
    update_own_version()
    local approved, fresh = `{WEB}/{NOTICES}`, `{OUT}/{NOTICES}`
    local generated = process.shell(ctx, [[
        set -e
        cargo fetch --locked --manifest-path crates/fino-playground/Cargo.toml
        python3 release/notice-draft/playground.py \
            --toolchain "$(rustc +1.100.1 --print sysroot)" \
            --registry-cache "${CARGO_HOME:-$HOME/.cargo}"/registry/cache/index.crates.io-* \
            --emscripten "$(dirname "$(command -v emcc)")" \
            --map "$1" --out "$2"
    ]], {LINK_MAP, fresh}, {stdout = "inherit", stderr = "inherit"})
    if not generated.success then
        process.exit(ctx, 1, "the notices were not generated")
    end
    if fs.read(ctx, approved) ~= fs.read(ctx, fresh) then
        -- The numbers of the texts move with every change.
        process.shell(ctx, [[diff -I '^  Texts: ' -I '^Text [0-9]*$' "$1" "$2" | head -n 40]], {approved, fresh}, {stdout = "inherit", stderr = "inherit"})
        process.exit(ctx, 1, `{approved} is out of date. {fresh} is the text to review and approve in its place`)
    end
end

--- The files that the site serves, in a directory named after their content. A
--- browser that kept an old file can then never mix it with a new one.
local function served(): ({string}, string)
    local names: {string} = {}
    local sums: {string} = {}
    for _, entry in fs.list(ctx, DIST) do
        if not ONLY_TESTS[entry.name] then
            table.insert(names, entry.name)
            table.insert(sums, hash.sha256(fs.read(ctx, `{DIST}/{entry.name}`)))
        end
    end
    return names, `playground/{string.sub(hash.sha256(table.concat(sums)), 1, 12)}`
end

local function install(site: string)
    local names, directory = served()
    if fs.metadata(ctx, `{site}/playground`) then
        fs.rmdir(ctx, `{site}/playground`, {recursive = true})
    end
    fs.mkdir(ctx, `{site}/{directory}`, {parents = true})
    for _, name in names do
        fs.copy_file(ctx, `{DIST}/{name}`, `{site}/{directory}/{name}`)
    end
end

--- Every complete script of a page, with what the page says about its result.
local function trials(page: string): {Trial}
    local found: {Trial} = {}
    local files: {[string]: string} = {}
    local blocks = samples.blocks(fs.read(ctx, `docs/{page}`))
    for index, block in blocks do
        local options = block.options
        for _, name in string.split(options.files or "", ",") do
            if name ~= "" then
                files[name] = if string.sub(name, -1) == "/" then "" else "sample\n"
            end
        end
        local before, after = samples.wrapping(block)
        -- The reference names the file of a block in the text above it.
        local name = options.file or string.match(block.lead, "^File `([^`]+)`:$")
        if name then
            files[name] = before .. block.body .. after
            continue
        end
        -- A block without a statement that needs a module is a signature.
        if block.lang ~= "luau" or options.skip or options.check or options.mcp
            or not string.find(before .. block.body, "require(", 1, true) then
            continue
        end
        local arguments = options.args or string.match(block.lead, "%(run with the arguments `([^`]+)`[;)]") or ""
        local args: {string} = {}
        for word in string.gmatch(arguments, "%S+") do
            table.insert(args, word)
        end
        local trial: Trial = {
            sample = {
                page = page, line = block.first, body = block.body, before = before, after = after,
                path = options.name or "sample.luau", args = json.array(args), files = table.clone(files),
            },
            status = tonumber(options.fails or string.match(block.lead, "ends with exit status (%d+)%)")) or 0,
        }
        for next_index = index + 1, #blocks do
            local shown = blocks[next_index]
            if shown.options.output or shown.lead == "Output:" then
                trial.stdout = shown.body
            elseif shown.options.stderr or shown.lead == "Standard error:" then
                trial.stderr = shown.body
            else
                break
            end
        end
        table.insert(found, trial)
        -- In the reference, a file is only there for the example below it.
        if string.sub(page, 1, 10) == "reference/" then
            files = {}
        end
    end
    return found
end

--- Compares output with the text of a page, in which `...` stands for any text.
local function matches(expected: string, actual: string): boolean
    local function trimmed(text: string): string
        return (string.gsub(text, "%s+$", ""))
    end
    local parts = string.split(trimmed(expected), "...")
    local rest = trimmed(actual)
    if #parts == 1 then
        return parts[1] == rest
    end
    if string.sub(rest, 1, #parts[1]) ~= parts[1] then
        return false
    end
    rest = string.sub(rest, #parts[1] + 1)
    for index = 2, #parts - 1 do
        local _, last = string.find(rest, parts[index], 1, true)
        if not last then
            return false
        end
        rest = string.sub(rest, last + 1)
    end
    local ending = parts[#parts]
    return ending == "" or (#rest >= #ending and string.sub(rest, -#ending) == ending)
end

local function run(scope: task.Scope, command: {string}, sample: Sample): Result
    local directory = fs.temp_dir(ctx, scope)
    local function write(name: string, text: string)
        local path = `{directory}/{name}`
        if string.sub(name, -1) == "/" then
            fs.mkdir(ctx, path, {parents = true})
            return
        end
        fs.mkdir(ctx, assert(string.match(path, "^(.*)/")), {parents = true})
        fs.write(ctx, path, text)
    end
    for name, text in sample.files do
        write(name, text)
    end
    write(sample.path, sample.before .. sample.body .. sample.after)
    local arguments = table.clone(command)
    table.insert(arguments, sample.path)
    table.move(sample.args, 1, #sample.args, #arguments + 1, arguments)
    local child = process.spawn(ctx, scope, arguments, {cwd = directory})
    child.close_stdin()
    local output: {string} = {}
    local errors: {string} = {}
    local finished = task.channel(scope) :: task.Channel<true>
    scope.spawn(function()
        for chunk in child.read_stderr do
            table.insert(errors, chunk)
        end
        finished.send(true)
    end)
    for chunk in child.read_stdout do
        table.insert(output, chunk)
    end
    finished.next()
    local exit = child.wait()
    local function shown(chunks: {string}): string
        return (string.gsub(table.concat(chunks), string.gsub(directory, "%p", "%%%0"), SHOWN))
    end
    return {status = exit.status, stdout = shown(output), stderr = shown(errors)}
end

--- Whether a sample cannot have its result here: it uses something that is
--- missing, or it reads standard input.
local function excused(sample: Sample): boolean
    local result = assert(sample.result)
    for _, text in MISSING do
        if string.find(result.stdout .. result.stderr, text, 1, true) then
            return true
        end
    end
    return string.find(sample.body, "io.read", 1, true) ~= nil
end

local NO_OUTPUT = "prints nothing"

--- Why the page cannot offer to run this sample, or nil when it can.
local function problem(scope: task.Scope, cli: string, trial: Trial): string?
    local result = run(scope, {"node", cli}, trial.sample)
    trial.sample.result = result
    if result.status ~= trial.status then
        local first = string.match(result.stderr, "[^\n]+") or `status {result.status}`
        return first
    elseif trial.stderr and not matches(trial.stderr, result.stderr) then
        return "other text on standard error than the page shows"
    elseif trial.stdout then
        return if matches(trial.stdout, result.stdout) then nil else "other output than the page shows"
    elseif trial.stderr then
        return nil
    elseif result.stdout == "" then
        return NO_OUTPUT
    end
    local native = run(scope, {"fino"}, trial.sample)
    return if native.stdout == result.stdout then nil else "other output than the fino command"
end

local function run_samples()
    local root = string.gsub(process.run(ctx, {"pwd"}).stdout or "", "\n$", "")
    local cli = `{root}/{DIST}/cli.mjs`
    local all: {Trial} = {}
    for _, path in fs.glob(ctx, "docs", "**/*.md") do
        for _, trial in trials(string.sub(path, #"docs/" + 1)) do
            table.insert(all, trial)
        end
    end
    local working: {Sample} = {}
    local different: {[string]: number} = {}
    local started = 0
    task.scope(ctx, function(scope)
        for _ = 1, AT_ONCE do
            scope.spawn(function()
                while started < #all do
                    started += 1
                    local trial = all[started]
                    local reason = problem(scope, cli, trial)
                    if reason then
                        local page = trial.sample.page
                        io.write_line(ctx, `{page}:{trial.sample.line}: {reason}`)
                        if reason ~= NO_OUTPUT and not excused(trial.sample) then
                            different[page] = (different[page] or 0) + 1
                        end
                    else
                        table.insert(working, trial.sample)
                    end
                end
            end)
        end
    end)
    table.sort(working, function(a: Sample, b: Sample): boolean
        return if a.page == b.page then a.line < b.line else a.page < b.page
    end)
    local _, directory = served()
    fs.write(ctx, `{OUT}/site.json`, json.encode({directory = directory, samples = json.array(working)}))
    io.write_line(ctx, `{#working} of {#all} samples run in the playground`)
    if #working == 0 then
        process.exit(ctx, 1, "no sample runs, so the module does not work")
    end
    local wrong: {string} = {}
    for page, count in different do
        if count ~= DIFFERENT[page] then
            table.insert(wrong, `{page}: {count} samples give another result here, {DIFFERENT[page] or 0} are known`)
        end
    end
    for page in DIFFERENT do
        if not different[page] then
            table.insert(wrong, `{page}: no sample gives another result here, so remove it from DIFFERENT`)
        end
    end
    if #wrong > 0 then
        table.sort(wrong)
        process.exit(ctx, 1, table.concat(wrong, "\n"))
    end
end

local command, site = argv[1], argv[2]
if command == "build" and #argv == 1 then
    build()
elseif command == "notices" and #argv == 1 then
    check_notices()
elseif command == "samples" and #argv == 1 then
    run_samples()
elseif command == "install" and #argv == 2 then
    install(site)
else
    process.exit(ctx, 2, "usage: fino scripts/playground.luau build | notices | samples | install SITE")
end
