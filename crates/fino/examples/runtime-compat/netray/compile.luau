--!strict
-- fino: script
local compiler = require("../src/Compiler")
local host = require("@fino/host")
local fs = require("@fino/fs")

local ctx, args = host.arguments(...)
local input = assert(args[1], "expected input schema")
local output = assert(args[2], "expected output directory")
local schema = fs.read_bounded(ctx, input, 4096)
local compiled = compiler.compile(schema, "Research")
assert(compiled.metadata.remoteScope == "Foo", "expected the schema to override the Research fallback")

fs.mkdir(ctx, output, {parents = true})
fs.write(ctx, output .. "/Server.luau", compiled.server)
fs.write(ctx, output .. "/Client.luau", compiled.client)
fs.write(ctx, output .. "/Types.luau", compiled.types)
fs.write(ctx, output .. "/Schema.idl", schema)
