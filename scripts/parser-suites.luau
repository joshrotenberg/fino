--!strict
-- fino: script
-- Fetch the conformance suites for the data parsers at their pinned commits.
-- `crates/fino/tests/conformance.rs` reads them from FINO_PARSER_SUITES.
-- Usage: fino scripts/parser-suites.luau DIRECTORY
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

type Suite = {name: string, repository: string, commit: string, license: string, paths: {string}}

-- When a commit changes, run the tests and bring their lists up to date.
local SUITES: {Suite} = {
    {
        name = "json",
        repository = "https://github.com/nst/JSONTestSuite",
        commit = "1ef36fa01286573e846ac449e8683f8833c5b26a",
        license = "MIT",
        paths = {"LICENSE", "test_parsing", "test_transform"},
    },
    {
        name = "toml",
        repository = "https://github.com/toml-lang/toml-test",
        commit = "96fd088448ec0f4d9f061c730ed7854399c46faf",
        license = "MIT",
        paths = {"LICENSE", "tests"},
    },
    {
        -- The `data` branch, generated from the suite's sources.
        name = "yaml",
        repository = "https://github.com/yaml/yaml-test-suite",
        commit = "6ad3d2c62885d82fc349026c136ef560838fdf3d",
        license = "MIT",
        paths = {"*"},
    },
    {
        name = "csv",
        repository = "https://github.com/max-mapper/csv-spectrum",
        commit = "d30e80f8b99d2eecb3778f1d7b9ed1cb425502ec",
        license = "BSD-2-Clause",
        paths = {"package.json", "csvs", "json"},
    },
}

local ATTEMPTS = 3

-- A Git hook sets these, and they would send the commands to its repository.
local GIT_ENVIRONMENT: {[string]: string | false} = {
    GIT_DIR = false, GIT_WORK_TREE = false, GIT_INDEX_FILE = false, GIT_COMMON_DIR = false,
}

local directory = argv[1] or error("usage: fino scripts/parser-suites.luau DIRECTORY", 0)
fs.mkdir(ctx, directory, {parents = true})

for _, suite in SUITES do
    local checkout = `{directory}/{suite.name}`

    local function git(arguments: {string}): string
        local command = {"git", "-C", checkout, "-c", "core.autocrlf=false", "-c", "advice.detachedHead=false"}
        for _, argument in arguments do
            table.insert(command, argument)
        end
        local result = process.run(ctx, command, {env = GIT_ENVIRONMENT})
        if not result.success then
            error(`{suite.name}: git {arguments[1]} failed: {result.stderr or ""}`, 0)
        end
        return result.stdout or ""
    end

    -- Each step can run again, so a second run completes one that stopped.
    fs.mkdir(ctx, checkout, {parents = true})
    git({"init", "--quiet"})
    git({"config", "remote.origin.url", suite.repository})
    -- Leave out what the tests do not read, such as the parsers and results
    -- that JSONTestSuite carries.
    local patterns = {"sparse-checkout", "set", "--no-cone"}
    for _, path in suite.paths do
        table.insert(patterns, `/{path}`)
    end
    git(patterns)
    for attempt = 1, ATTEMPTS do
        local ok, message = pcall(function()
            git({"fetch", "--quiet", "--depth=1", "--filter=blob:none", "origin", suite.commit})
            git({"checkout", "--quiet", "--detach", suite.commit})
        end)
        if ok then
            break
        elseif attempt == ATTEMPTS then
            error(message, 0)
        end
        io.write_error_line(ctx, `{suite.name}: attempt {attempt} failed, trying again`)
    end
    io.write_line(ctx, `{suite.name}: {suite.repository} at {suite.commit} ({suite.license})`)
end
