--!strict
-- fino: script
local host = require("@fino/host")
local _, argv = host.arguments(...)

type Callbacks = { number: (number) -> () }
type Parser = { run: () -> () }
type Codec = {
    decode: (string, number?, unknown?) -> {unknown},
    encode: (unknown, unknown?) -> string,
    newparser: (string, Callbacks) -> Parser,
    newfileparser: (string, Callbacks) -> Parser,
}

-- SAX captures io.open during initialization, even for string input.
local globals = getfenv(0)
local previous_io = globals.io
globals.io = { open = function() error("this fixture only parses strings", 2) end }
local ok, loaded = pcall(function(): any return require("lunajson") end)
globals.io = previous_io
if not ok then
    error(tostring(loaded), 0)
end

local json: Codec = loaded
assert(rawequal(json, require("jsonalias")))
local sum = 0
local callbacks: Callbacks = {
    number = function(number) sum += number end,
}
if argv[1] == "invalid" then
    json.decode("[1,]")
elseif argv[1] == "file" then
    json.newfileparser("fixture.json", callbacks)
end

local null = {}
local value = json.decode('["Fino",{"qty":2},null,"\\uD83D\\uDE80"]', 1, null)
assert(value[3] == null)
local encoded: string = json.encode(value, null)
json.newparser(encoded, callbacks).run()
assert(sum == 2)
print(encoded)
