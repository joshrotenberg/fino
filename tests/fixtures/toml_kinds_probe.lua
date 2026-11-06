-- Private kind-preservation proof; not the public fino.toml API.
local engine = assert(loadfile(assert(arg[1])))()
local function parse(text) return engine.parse(text, {load_from_string=true}) end
local checks = 0
local function check(condition, label)
  assert(condition, label)
  checks = checks + 1
end
local function same(a, b)
  check(type(a)==type(b), 'value type changed')
  if type(a) ~= 'table' then check(a==b, 'scalar changed'); return end
  check(engine.kind(a)==engine.kind(b), 'container/temporal kind changed')
  check(getmetatable(a)==nil and getmetatable(b)==nil, 'public metatable')
  for key, value in next, a do same(value, rawget(b,key)) end
  for key in next, b do check(rawget(a,key)~=nil, 'extra key') end
end
local open = io.open
io.open = function() error('KIND_CODEC_MUST_NOT_READ_FILES') end
local success, failure = pcall(function()

for _, source in ipairs({'', '   ', '# comment', '\n\t# café\n'}) do
  local doc = parse(source)
  check(engine.kind(doc)=='object' and next(doc)==nil, 'empty document is an object')
  same(doc, parse(engine.encode(doc)))
end
local doc = parse([=[
array=[]
object={}
nested=[[], {}, [[], {}], {a=[], b={}}]
dotted.leaf=[]
[empty]
[parent.child]
[[workers]]
[[workers]]
array=[]
object={}
]=])
check(engine.kind(doc)=='object', 'document kind')
check(engine.kind(doc.array)=='array' and engine.kind(doc.object)=='object', 'empty value kinds')
check(engine.kind(doc.empty)=='object' and engine.kind(doc.parent)=='object'
  and engine.kind(doc.parent.child)=='object', 'explicit/implicit table kinds')
check(engine.kind(doc.dotted)=='object' and engine.kind(doc.dotted.leaf)=='array', 'dotted paths')
check(engine.kind(doc.workers)=='array' and engine.kind(doc.workers[1])=='object', 'table array kind')
for _=1,4 do local again=parse(engine.encode(doc)); same(doc,again); doc=again end
-- Append/remove/edit the original tables; metadata survives normal mutations.
doc.array[1]=false; doc.object.name='kept'; table.insert(doc.workers,engine.object())
same(doc, parse(engine.encode(doc)))

for _, source in ipairs({'x=[{a={b=[]}, c=[]},{a={b={}}, c={}}]',
    '[[a]]\n[a.b]\nx=[]\n[[a.b.c]]\nd={}\n[[a]]\n[a.b]\nx={}',
    'x={a.b=[], a.c={}}', 'x=[{a.b=[]}, {a.c={}}]'}) do
  local nested=parse(source)
  same(nested,parse(engine.encode(nested)))
end
for _, source in ipairs({'x=[1,,2]', 'x=[{a=[], a={}}]', 'x=[{a=[]},,{}]',
    'x=[{a=[]} trailing]', 'x=[1979-05-27 07:32:00junk,1]'}) do
  check(not pcall(parse,source), 'malformed nested container/temporal accepted')
end
table.remove(doc.array); doc.object.name=nil; doc.workers={engine.object()}
doc.workers=engine.array(doc.workers)
same(doc, parse(engine.encode(doc)))

local child = {}
local source = {child}
local copy = engine.array(source)
check(copy~=source and rawequal(copy[1],child), 'array copy must be shallow')
copy=engine.object({child=child})
check(rawequal(copy.child,child), 'object copy must be shallow')
check(engine.kind(engine.array())=='array' and engine.kind(engine.object())=='object', 'empty constructors')
local converted = engine.object(engine.array())
check(engine.kind(converted)=='object', 'explicit empty reclassification')
local a=engine.array(); a.key=1
check(not pcall(engine.encode,{value=a}), 'mutated array keys must fail')
a.key=nil; a[2]=1
check(not pcall(engine.encode,{value=a}), 'mutated sparse array must fail')
local o=engine.object(); o[1]=1
check(not pcall(engine.encode,{value=o}), 'mutated object keys must fail')
check(not pcall(engine.encode,engine.array()), 'document cannot be an array')

local temporal_cases = {
  {'datetime','1979-05-27T07:32:00Z'},
  {'datetime','1979-05-27t07:32:00z'},
  {'datetime','1979-05-27T07:32:00.12345678901234567890-07:30'},
  {'datetime-local','1979-05-27T07:32:00'},
  {'datetime-local','1979-05-27 07:32:00.000001'},
  {'date-local','2000-02-29'},
  {'time-local','07:32:00'},
  {'time-local','07:32:00.' .. string.rep('1234567890',8)},
}
for _, case in ipairs(temporal_cases) do
  local kind,text=case[1],case[2]
  local t=engine.temporal(kind,text)
  check(engine.kind(t)=='temporal' and t.kind==kind and t.text==text, 'explicit temporal fields')
  same(t, parse('value=' .. text).value)
  -- Identical text as an ordinary string stays a string, including inside arrays.
  local mixed=engine.object({typed=t,plain=text,values=engine.array({t,text})})
  local again=parse(engine.encode(mixed))
  same(mixed,again)
  check(type(again.plain)=='string' and again.plain==text, 'date-looking string retyped')
end
-- Even invalid date-looking text is still a completely ordinary string.
for _, text in ipairs({'2023-02-29','99:99:99','1979-05-27 extra','1979-05-27T00:00:00Z#x',
    '', '12345', 'date\n1979-05-27', '1979-05-27\0'}) do
  check(parse(engine.encode({value=text})).value==text, 'ordinary date-like text changed')
end
local t=engine.temporal('date-local','2024-02-29')
t.text='2020-02-29'; same(t,parse(engine.encode({value=t})).value)
t.kind='time-local'; t.text='12:30:00'; same(t,parse(engine.encode({value=t})).value)
for _, case in ipairs({{'date-local','2023-02-29'}, {'time-local','24:00:00'},
    {'datetime','2024-02-29'}, {'date-local','2024-02-29\nx=1'},
    {'date-local','2024-02-29 #comment'}, {'time-local','07:32:00Z'},
    {'other','2024-02-29'}, {'datetime','2024-01-01T00:00:00+24:00'}}) do
  check(not pcall(engine.temporal,case[1],case[2]), 'invalid/mismatched temporal accepted')
  t.kind,t.text=case[1],case[2]
  check(not pcall(engine.encode,{value=t}), 'invalid edited temporal accepted')
end
t.kind,t.text='date-local','2024-02-29'; t.extra=1
check(not pcall(engine.encode,{value=t}), 'extra temporal fields must not disappear')
t.extra=nil; t.text={}
check(not pcall(engine.encode,{value=t}), 'non-string temporal text')
t.text=nil
check(not pcall(engine.encode,{value=t}), 'missing temporal text')
local short=engine.temporal('time-local','07:32')
check(short.text=='07:32:00', 'upstream short time normalization')
same(short,parse(engine.encode({value=short})).value)
-- Plain lookalikes remain objects, never recognized by field names alone.
local lookalike=engine.object({kind='date-local',text='2024-02-29'})
same(lookalike,parse(engine.encode({value=lookalike})).value)
local hooks=0
local hostile=setmetatable({}, {__pairs=function() hooks=hooks+1; error('PAIRS') end,
  __index=function() hooks=hooks+1; error('INDEX') end, __len=function() hooks=hooks+1; error('LEN') end})
check(not pcall(engine.array,hostile) and not pcall(engine.object,hostile) and hooks==0,
  'container constructors must not invoke user hooks')
setmetatable(t,getmetatable(hostile))
check(not pcall(engine.encode,{value=t}) and hooks==0, 'temporal edits must not invoke user hooks')
local weak=setmetatable({}, {__mode='v'})
do
  weak[1]=engine.array(); weak[2]=engine.object(); weak[3]=engine.temporal('date-local','2024-02-29')
end
collectgarbage('collect'); collectgarbage('collect')
check(next(weak)==nil, 'kind metadata must not retain discarded values')
same(doc,parse(engine.encode(doc)))
end)
io.open=open
if not success then error(failure,0) end
print('TOML_KINDS\t' .. _VERSION .. '\tchecks=' .. checks)
-- A TOML 1.0 subset for independent Python tomllib decoding. No key-order promise.
print(engine.encode({array=engine.array(), object=engine.object(),
  nested=engine.array({engine.array(),engine.object()}),
  plain='2024-02-29', date=engine.temporal('date-local','2024-02-29'),
  time=engine.temporal('time-local','07:32:00.123456'),
  localtime=engine.temporal('datetime-local','2024-02-29T07:32:00'),
  offset=engine.temporal('datetime','2024-02-29T07:32:00-07:30')}))
