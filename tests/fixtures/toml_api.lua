-- Shared public API corpus in embedded and relocated ordinary Lua.
local t=require('fino.toml')
local output,open,exit,write,require_before=print,io.open,os.exit,io.write,require
local native=io.stdout
local effects=0
local function forbidden() effects=effects+1; error('UNEXPECTED_TOML_EFFECT',0) end
print,io.open,os.exit,io.write,require=forbidden,forbidden,forbidden,forbidden,forbidden
local ok,problem=pcall(function()
  local function failure(kind,value,err)
    assert(value==nil and type(err)=='table' and getmetatable(err)==nil and err.kind==kind
      and type(err.message)=='string')
    for key in next,err do assert(key=='kind' or key=='message' or key=='line') end
    if err.line~=nil then assert(type(err.line)=='number' and err.line>=1) end
  end
  assert(select('#',t.decode(''))==2 and select('#',t.encode({}))==2)
  assert(select('#',t.decode('bad'))==2 and select('#',t.encode(nil))==2)
  local v,e=t.decode('a=[]\no={}\ns="2024-02-29"\nd=2024-02-29\nb=false')
  assert(e==nil and v.s=='2024-02-29' and v.b==false and v.d.kind=='date-local')
  table.insert(v.a,1);table.remove(v.a)
  v.o.kept=false;v.d.text='2020-02-29'
  local again=assert(t.decode((assert(t.encode(v)))))
  assert(again.s=='2024-02-29' and again.d.text=='2020-02-29' and again.o.kept==false)
  -- Empty kind is tested by explicit object-only insertion: array rejects it.
  again.a.key=1;failure('encode',t.encode(again));again.a.key=nil
  local child={x=1};local original={child}
  local array=t.array(original);assert(array~=original and rawequal(array[1],child))
  local object=t.object({child=child});assert(rawequal(object.child,child))
  assert(t.encode(t.object())=='')
  failure('encode',t.encode(t.array()))
  assert(select('#',t.array())==1 and select('#',t.object())==1)
  for _,case in ipairs({{'datetime','2024-02-29T07:32:00.12345678901234567890-07:30'},
      {'datetime-local','2024-02-29 07:32:00'}, {'date-local','2024-02-29'},
      {'time-local','07:32:00.'..string.rep('1234567890',8)}}) do
    local d=t.temporal(case[1],case[2]);assert(select('#',t.temporal(case[1],case[2]))==1)
    local round=assert(t.decode((assert(t.encode({d=d,s=case[2],a=t.array({d,case[2]})})))))
    assert(round.d.kind==case[1] and round.d.text==case[2] and round.s==case[2]
      and round.a[1].text==case[2] and round.a[2]==case[2])
    d.text='not a date';failure('encode',t.encode({d=d}))
  end
  local d=t.temporal('date-local','2024-02-29');d.extra=true
  failure('encode',t.encode({d=d}));d.extra=nil;d.text=nil
  failure('encode',t.encode({d=d}))
  for _,number in ipairs({math.mininteger,math.maxinteger,0.0,-0.0,1.0,0.1,math.huge,-math.huge}) do
    local r=assert(t.decode((assert(t.encode({n=number}))))).n
    assert(math.type(r)==math.type(number) and r==number)
    if number==0 then assert(1/r==1/number) end
  end
  local nan=assert(t.decode((assert(t.encode({n=0/0}))))).n;assert(nan~=nan)
  for _,source in ipairs({'x=1\nx=2','x=2023-02-29','x=[1,,2]','x=1 trailing',
      'x=9223372036854775808','x=-9223372036854775809','x=0xffffffffffffffff',
      'x=1e309','x="\255"','x="\\uD800"','[a]\nx=1\n[a]\ny=2'}) do
    failure('decode',t.decode(source))
  end
  local _,err=t.decode('x=1\ny=\n');assert(err.line==2)
  for _,value in ipairs({function() end,native,coroutine.create(function() end),
      {[2]=1},{[1]=1,key=2},{[false]=1},{[0]=1},{[-1]=1},{[1.5]=1},
      {['\255']=1},{bad='\255'}}) do
    failure('encode',t.encode({value=value}))
  end
  local cycle={};cycle.self=cycle;failure('encode',t.encode(cycle))
  local meta={__index=forbidden,__pairs=forbidden,__len=forbidden,__tostring=forbidden,__eq=forbidden}
  failure('encode',t.encode(setmetatable({},meta)))
  local temporal=t.temporal('date-local','2024-02-29');setmetatable(temporal,meta)
  failure('encode',t.encode({d=temporal}))
  for _,helper in ipairs({t.array,t.object}) do
    assert(not pcall(helper,setmetatable({},meta)) and not pcall(helper,42)
      and not pcall(helper,{},nil))
  end
  assert(not pcall(t.array,{x=1}) and not pcall(t.object,{1}))
  assert(not pcall(t.encode) and not pcall(t.encode,{},nil))
  assert(not pcall(t.decode) and not pcall(t.decode,{}) and not pcall(t.decode,'',nil))
  assert(not pcall(t.temporal,'date-local','2023-02-29'))
  assert(not pcall(t.temporal,'date-local','2024-02-29',nil))
  assert(not pcall(t.temporal,'date-local') and not pcall(t.temporal,{},{}))
  local deep={};for _=1,127 do deep={child=deep} end
  assert(t.encode(deep));failure('encode',t.encode({child=deep}))
  assert(t.decode('x='..string.rep('[',127)..'0'..string.rep(']',127)))
  failure('decode',t.decode('x='..string.rep('[',128)..'0'..string.rep(']',128)))
  failure('decode',t.decode('x='..string.rep('[',1000)..'0'..string.rep(']',1000)))
  local size=16*1024*1024
  assert(t.decode('#'..string.rep('a',size-1)))
  failure('decode',t.decode('#'..string.rep('a',size)))
  failure('encode',t.encode({x=string.rep('a',size)}))
end)
print,io.open,os.exit,io.write,require=output,open,exit,write,require_before
assert(effects==0)
assert(ok,problem)
print('TOML_API: fixed arity, raw validation, native kinds, no callbacks/I/O, limits and returned failures')
