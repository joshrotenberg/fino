--!strict
-- fino: script
-- Copies the files of a Taro release that fino contains into vendor/taro, and
-- records their hashes. Run it from the root of the checkout:
--   fino scripts/vendor-taro.luau v0.3.0
-- `crates/fino/tests/taro.rs` fails for a file that differs from its hash.
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local json = require("@fino/json")
local paths = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local REPOSITORY = "https://github.com/fino-run/taro"
local DIRECTORY = "vendor/taro"
-- The modules of `MODULES` in crates/fino/src/taro/compiler.rs, and the
-- libraries that crates/fino/build.rs compiles.
local FILES = {
    "LICENSE",
    "lib/core.taro",
    "lib/schema.taro",
    "lib/task.taro",
    "lib/test.taro",
    "src/macros.luau",
    "src/reader.luau",
    "src/signatures.luau",
    "src/tags.luau",
    "src/taro.luau",
    "src/types.luau",
}

local tag = argv[1]
if tag == nil or #argv ~= 1 or string.sub(tag, 1, 1) == "-" then
    process.exit(ctx, 2, "usage: fino scripts/vendor-taro.luau TAG")
end

local function git(args: {string}): string
    local command = {"git"}
    table.move(args, 1, #args, 2, command)
    local result = process.run(ctx, command, {timeout = 120})
    if not result.success then
        error(`git {table.concat(args, " ")}: {result.stderr}`, 0)
    end
    return (string.gsub(result.stdout or "", "%s+$", ""))
end

task.scope(ctx, function(scope)
    local checkout = paths.join(ctx, fs.temp_dir(ctx, scope), "taro")
    git({"clone", "--quiet", "--depth", "1", "--branch", tag, REPOSITORY, checkout})
    local lines: {string} = {}
    for index, name in FILES do
        local text = fs.read(ctx, paths.join(ctx, checkout, name))
        fs.write(ctx, `{DIRECTORY}/{name}`, text)
        table.insert(lines, `    {json.encode(name)}: "{hash.sha256(text)}"{if index < #FILES then "," else ""}`)
    end
    local commit = git({"-C", checkout, "rev-parse", "HEAD"})
    table.insert(lines, 1, "{")
    table.insert(lines, 2, `  "tag": {json.encode(tag)},`)
    table.insert(lines, 3, `  "commit": "{commit}",`)
    table.insert(lines, 4, '  "files": {')
    table.insert(lines, "  }")
    table.insert(lines, "}\n")
    fs.write(ctx, `{DIRECTORY}/release.json`, table.concat(lines, "\n"))
end)
print(`{DIRECTORY} holds Taro {tag}`)
