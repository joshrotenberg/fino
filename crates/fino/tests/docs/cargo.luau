#!/usr/bin/env fino
--!strict
-- fino: script
-- Stands in for Cargo when the documentation samples run. `cargo build` is
-- done already, `cargo run` starts the built runner or an example, and the
-- other commands only have their arguments checked. An argument or a name that
-- the workspace does not have is an error, as it is in Cargo.
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

type Manifest = {
    bin: {{name: string}}?,
    features: {[string]: {string}}?,
    package: {name: string}?,
    profile: {[string]: unknown}?,
    workspace: {members: {string}}?,
}

local root = env.get(ctx, "FINO_DOCS_ROOT") or error("FINO_DOCS_ROOT is not set", 0)
local cargo = env.get(ctx, "FINO_DOCS_CARGO") or error("FINO_DOCS_CARGO is not set", 0)

-- A wrong FINO_DOCS_CARGO could name this file. One level is enough to notice.
if env.get(ctx, "FINO_DOCS_STAND_IN") ~= nil then
    error("the stand-in for Cargo started itself", 0)
end

local function manifest(directory: string): Manifest
    return (toml.decode(fs.read(ctx, directory .. "/Cargo.toml")) :: any) :: Manifest
end

local workspace = manifest(root)
local packages: {[string]: boolean} = {}
for _, member in assert(workspace.workspace).members do
    packages[assert(manifest(`{root}/{member}`).package).name] = true
end
local fino = manifest(root .. "/crates/fino")

local function target(kind: string, directory: string): (string) -> ()
    return function(name)
        if fs.metadata(ctx, `{root}/crates/fino/{directory}/{name}.rs`) == nil then
            error(`no {kind} {name}`, 0)
        end
    end
end

local known: {[string]: (string) -> ()} = {
    ["-p"] = function(name)
        if not packages[name] then
            error(`no package {name}`, 0)
        end
    end,
    ["--bin"] = function(name)
        if name ~= "fino" then
            error(`no binary {name}`, 0)
        end
    end,
    ["--example"] = target("example", "examples"),
    ["--features"] = function(names)
        for _, name in string.split(names, ",") do
            if assert(fino.features)[name] == nil then
                error(`no feature {name}`, 0)
            end
        end
    end,
    ["--profile"] = function(name)
        if (workspace.profile or {} :: {[string]: unknown})[name] == nil then
            error(`no profile {name}`, 0)
        end
    end,
    ["--test"] = target("test", "tests"),
}
local switches = {["--all-targets"] = true, ["--locked"] = true, ["--quiet"] = true, ["--release"] = true}
local commands = {build = true, clippy = true, fmt = true, run = true, test = true}

local index = 1
if string.match(argv[1] or "", "^%+[%w.-]+$") then
    index += 1
end
local command = argv[index] or "(none)"
if not commands[command] then
    error(`unknown command {command}`, 0)
end
local example: string?
local rest: {string} = {}
index += 1
while index <= #argv do
    local word = argv[index]
    if word == "--" then
        rest = table.move(argv, index + 1, #argv, 1, {})
        break
    end
    local check = known[word]
    if check ~= nil then
        index += 1
        local value = argv[index] or error(`{word} needs a value`, 0)
        check(value)
        if word == "--example" then
            example = value
        end
    elseif not switches[word] then
        error(`unknown argument {word}`, 0)
    end
    index += 1
end

if command ~= "run" then
    local text = table.concat(rest, " ")
    if text ~= "" and not (command == "clippy" and text == "-D warnings") then
        error(`unknown argument {text}`, 0)
    end
    return
end

local program = {"fino"}
if example ~= nil then
    program = {
        cargo, "run", "--quiet", "--locked", "--manifest-path", `{root}/Cargo.toml`,
        "-p", "fino", "--features", "mcp,sqlite", "--example", example, "--",
    }
end
table.move(rest, 1, #rest, #program + 1, program)
local result = process.run(ctx, program, {
    stdout = "inherit",
    stderr = "inherit",
    env = {FINO_DOCS_STAND_IN = "1"},
})
if not result.success then
    error(`cargo run exited with status {result.status}`, 0)
end
