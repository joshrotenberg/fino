-- Exercises only the partial derived engine, without exposing fino.toml.
local engine = assert(loadfile(arg[1]))()
local cases = assert(loadfile(arg[2]))()
local simulated_math = setmetatable({maxinteger=2147483647}, {__index=math})
local unsupported = assert(loadfile(arg[1], 't', setmetatable({math=simulated_math}, {__index=_G})))
local supported, message = pcall(unsupported)
assert(not supported and message:find('native signed 64-bit',1,true))
local function parse(text, options)
  options = options or {}
  options.load_from_string = true
  return engine.parse(text, options)
end
local open = io.open
io.open = function() error('CODEC_MUST_NOT_READ_FILES') end
for _, case in ipairs(cases) do
  local source, expected = case[1], case[2]
  local ok, doc = pcall(parse, 'x=' .. source)
  if expected then
    assert(ok, source .. ': ' .. tostring(doc))
    assert(math.type(doc.x) == 'integer' and tostring(doc.x) == expected, source)
    local encoded = engine.encode(doc)
    local again = parse(encoded)
    assert(math.type(again.x) == 'integer' and tostring(again.x) == expected, source)
  else
    assert(not ok, 'accepted invalid/unrepresentable integer: ' .. source)
    assert(not pcall(parse, 'x=[' .. source .. ']'), source)
    assert(not pcall(parse, 'x={n=' .. source .. '}'), source)
  end
end
for _, value in ipairs({0.0, -0.0, 1.0, -1.0, 0.1, -0.1, 1e20, 1e-20,
    math.pi, 2^-1074, 0x1.fffffffffffffp1023, math.mininteger*1.0, math.maxinteger*1.0}) do
  local text = engine.encode({x=value})
  local again = parse(text).x
  assert(math.type(again) == 'float' and again == value, text)
  if value == 0 then assert(1/again == 1/value, 'zero sign changed') end
end
for _, token in ipairs({'1e309','-1e309','1.7976931348623159e308'}) do
  assert(not pcall(parse, 'x=' .. token), token)
end
local special = parse('a=inf\nb=-inf\nc=nan')
assert(special.a==math.huge and special.b==-math.huge and special.c~=special.c)
local again = parse(engine.encode(special))
assert(again.a==math.huge and again.b==-math.huge and again.c~=again.c)
local underflow = parse('x=-1e-9999').x
assert(math.type(underflow)=='float' and underflow==0 and 1/underflow==-math.huge)
local quoted = parse('x="9223372036854775808"')
assert(quoted.x=='9223372036854775808')
local fraction = string.rep('1234567890',8)
local temporal = parse('x=07:32:00.' .. fraction).x
assert(engine.kind(temporal) == 'temporal' and temporal.kind == 'time-local'
  and temporal.text == '07:32:00.' .. fraction)

-- Exercise the internal encoder pcall; locale preflight uses its captured
-- original formatter and does not bypass this error-identity regression.
local format = string.format
local getters = 0
local marker = setmetatable({}, {__tostring=function() getters=getters+1; error('STRINGIFIED') end,
                               __index=function() getters=getters+1; error('GETTER') end})
for _, error_value in ipairs({marker, false, 42}) do
  string.format = function() error(error_value, 0) end
  local ok, failure = pcall(engine.encode, {x=0.5})
  string.format = format
  assert(not ok and rawequal(failure,error_value) and getters==0)
end
string.format = function() error(nil,0) end
local ok, failure = pcall(engine.encode,{x=0.5})
string.format = format
local _, native_nil_error = pcall(error,nil,0)
assert(not ok)
if native_nil_error == nil then assert(failure==nil)
else assert(type(failure)=='string' and failure:find(native_nil_error,1,true)) end
for _, text in ipairs({'plain formatting failure', 'literal.lua:42: keep this entire message'}) do
  string.format = function() error(text,0) end
  ok, failure = pcall(engine.encode,{x=0.5})
  string.format = format
  assert(not ok and failure:find(text,1,true) and failure:find('While encoding',1,true))
end

local original = os.setlocale(nil,'numeric')
local comma = false
for _, name in ipairs({'de_DE.UTF-8','fr_FR.UTF-8','de_DE','fr_FR'}) do
  if os.setlocale(name,'numeric') and format('%.1f',0.5)~='0.5' then
    comma = true
    local success, message = pcall(parse,'x=0.5')
    assert(not success and message:find('dot-decimal',1,true))
    success,message = pcall(engine.encode,{x=0.5})
    assert(not success and message:find('dot-decimal',1,true))
    break
  end
end
assert(os.setlocale(original,'numeric'))
assert(parse(engine.encode({x=0.5})).x==0.5)
io.open = open
print('TOML_NUMERIC\t' .. _VERSION .. '\tcases=' .. #cases
  .. '\tint64/float/error identity passed\tcomma-locale=' .. tostring(comma))
