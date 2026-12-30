#!/usr/bin/env fino
--!strict
-- fino: script
-- Stands in for Cargo when the documentation samples run. `cargo build` is
-- done already, `cargo run` starts the built runner or an example, and
-- `cargo test` checks that the named targets exist.
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local root = assert(env.get(ctx, "FINO_DOCS_ROOT"), "FINO_DOCS_ROOT is not set")
local cargo = assert(env.get(ctx, "FINO_DOCS_CARGO"), "FINO_DOCS_CARGO is not set")

-- A wrong FINO_DOCS_CARGO could name this file. One level is enough to notice.
if env.get(ctx, "FINO_DOCS_STAND_IN") ~= nil then
    error("the stand-in for Cargo started itself", 0)
end

local index = 1
if string.sub(argv[1] or "", 1, 1) == "+" then
    index += 1
end
local command = argv[index]
local example: string?
local rest: {string} = {}
index += 1
while index <= #argv do
    local word = argv[index]
    if word == "--" then
        rest = table.move(argv, index + 1, #argv, 1, {})
        break
    elseif word == "--test" then
        index += 1
        local target = `{root}/crates/fino/tests/{argv[index]}.rs`
        assert(fs.metadata(ctx, target), `no test target {argv[index]}`)
    elseif word == "--example" then
        index += 1
        example = argv[index]
    end
    index += 1
end

if command == "run" then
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
else
    local known = {build = true, test = true, clippy = true, fmt = true}
    assert(command and known[command], `unexpected cargo command {command}`)
end
