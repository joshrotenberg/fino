-- Qualification of the immutable raw engine, NOT the future fino.toml API.
local engine = assert(loadfile(assert(arg[1])))()
local function parse(text, options)
  options = options or {}
  options.load_from_string = true
  return engine.parse(text, options)
end
local function observation(name, value)
  assert(value == true, 'unexpected qualification observation: ' .. name)
  print(name .. '\ttrue')
end
print('TOML_ENGINE\t' .. _VERSION .. '\t' .. engine._VERSION)
local open = io.open
io.open = function() error('STRING_CODEC_MUST_NOT_READ_FILES') end

local doc = parse([=[
title = "café"
enabled = false
"quoted.key" = "literal"
mixed = [1, true, "three"]
inline = { a = 1, b = 2 }
[server]
port = 8080
[[workers]]
name = "first"
[[workers]]
name = "second"
]=])
observation('valid.basic', doc.title == 'café' and doc.enabled == false
  and doc['quoted.key'] == 'literal' and doc.mixed[2] == true
  and doc.inline.b == 2 and doc.server.port == 8080
  and #doc.workers == 2 and doc.workers[2].name == 'second')
observation('valid.native-int64', parse('x=9223372036854775807').x == math.maxinteger
  and parse('x=-9223372036854775808').x == math.mininteger)
local kinds = {}
local conversions = {}
for _, kind in ipairs({'datetime','datetime-local','date-local','time-local'}) do
  conversions[kind] = function(text) kinds[kind] = text; return {kind=kind, value=text} end
end
local temporal = parse('a=1979-05-27T07:32:00Z\nb=1979-05-27T07:32:00\nc=1979-05-27\nd=07:32:00',
  {type_conversion=conversions})
observation('valid.temporal-callbacks', temporal.a.kind == 'datetime'
  and temporal.b.kind == 'datetime-local' and temporal.c.kind == 'date-local'
  and temporal.d.kind == 'time-local')
local special = parse('a=inf\nb=-inf\nc=nan')
observation('valid.special-floats', special.a == math.huge and special.b == -math.huge and special.c ~= special.c)
for name, source in pairs({duplicate='x=1\nx=2', trailing='x=1 garbage',
    date='x=2023-02-29', utf8='x="' .. string.char(255) .. '"',
    table='[a]\nx=1\n[a]\ny=2', array='x=[1,,2]'}) do
  observation('reject.' .. name, not pcall(parse, source))
end

-- These currently reproduce unsafe upstream behavior and must NOT become public
-- success policies. A later compatible engine/adapter must reject or preserve.
local ok, value = pcall(parse, 'x=9223372036854775808')
observation('hazard.overflow-dropped', ok and value.x == nil)
ok, value = pcall(parse, 'x=-9223372036854775809')
observation('hazard.negative-overflow-rounded', ok and value.x == math.mininteger)
ok, value = pcall(parse, 'x=0xffffffffffffffff')
observation('hazard.hex-overflow-wrapped', ok and value.x == -1)
local empty = parse('array=[]\nobject={}')
observation('hazard.empty-kind-lost', next(empty.array) == nil and next(empty.object) == nil
  and getmetatable(empty.array) == nil and getmetatable(empty.object) == nil)
local encoded = engine.encode({value='1979-05-27'})
local retyped = parse(encoded, {type_conversion={['date-local']=function(text) return {date=text} end}})
observation('hazard.date-looking-string-retyped', type(retyped.value) == 'table')
encoded = engine.encode({value={{['a b']=1}}})
observation('hazard.inline-key-invalid', not pcall(parse, encoded))
encoded = engine.encode({value=1.0})
observation('hazard.float-kind-lost', math.type(parse(encoded).value) == 'integer')
observation('hazard.string-size-option-ignored', pcall(parse, 'x="long text"', {max_filesize=1}))
local marker = {}
local format = string.format
string.format = function() error(marker, 0) end
ok, value = pcall(engine.encode, {value=0.5})
string.format = format
observation('hazard.encoder-error-identity-lost', not ok and value ~= marker)
io.open = open
