-- Shared public corpus in Fino and source-free relocated ordinary Lua.
local j = require('fino.json')
local output, exit, open, write, stderr, require_before, debug_before =
  print, os.exit, io.open, io.write, io.stderr, require, debug
local native = io.stdout
local effects = 0
local function forbidden() effects=effects+1; error('UNEXPECTED_JSON_EFFECT',0) end
print, os.exit, io.open, io.write, require, debug = forbidden, forbidden, forbidden, forbidden, forbidden, nil
io.stderr = {write=forbidden}
local ok, problem = pcall(function()
  local function failure(kind, value, err)
    assert(value==nil and type(err)=='table' and err.kind==kind and type(err.message)=='string')
    local n=0; for _ in pairs(err) do n=n+1 end; assert(n==2)
  end
  assert(j.encode(j.null)=='null')
  local v,e=j.decode('null'); assert(rawequal(v,j.null) and e==nil)
  v,e=j.decode('false'); assert(v==false and e==nil)
  assert(select('#',j.decode('false'))==2 and select('#',j.encode(false))==2)
  assert(select('#',j.decode('['))==2 and select('#',j.encode(nil))==2)
  assert(j.encode({})=='{}' and j.encode(j.array())=='[]' and j.encode(j.object())=='{}')
  assert(j.encode({1,2})=='[1,2]')
  v=assert(j.decode('[null,{},[],false]'))
  assert(v[0]==nil and #v==4 and rawequal(v[1],j.null) and v[4]==false)
  assert(getmetatable(v)==nil and j.encode(v[2])=='{}' and j.encode(v[3])=='[]')
  assert(j.encode(v)=='[null,{},[],false]')
  table.insert(v[3],'new');assert(j.encode(v[3])=='["new"]')
  table.remove(v[3]);assert(j.encode(v[3])=='[]')
  table.remove(v);assert(j.encode(v)=='[null,{},[]]')
  assert(j.decode('"\\uD83D\\uDE42"')=='🙂')
  assert(j.decode('"\\u0000"')=='\0')
  assert(j.encode('a\0\n"\\')=='"a\\u0000\\n\\"\\\\"')
  assert(j.decode(' \ttrue\r\n')==true)
  assert(j.decode('{"same":1,"same":null}').same==j.null)
  for _,n in ipairs({0,-1,1.25,0.1,9007199254740991,-9007199254740991}) do
    -- Parentheses select one value: Lua assert otherwise forwards text,nil.
    assert(j.decode((assert(j.encode(n))))==n)
  end
  assert(j.decode('1e-9999')==0) -- documented floating-point underflow
  for _,text in ipairs({'01','+1','1.','true false','[1,]','{"a":1,}',
    '/*c*/true','"\\uD800"','"\\uDC00"','"\\x41"','NaN','Infinity',
    '\239\187\191{}','"\255"','"\192\175"','"\237\160\128"','[','{','',
    '1e309','-1e309','9007199254740992','-9223372036854775808'}) do
    failure('decode',j.decode(text))
  end
  for _,value in ipairs({0/0,math.huge,-math.huge,9007199254740992,
      -9007199254740992,math.mininteger,'\255','\237\160\128',function() end,native,coroutine.create(function() end),
      {[2]='hole'}, {[1]='first',[3]='later'}, {[1]='array',lost='object'},
      {[0]=2,[1]='short'}, {[0]=-1}, {[0]=0,extra=true}, {[-1]=1}, {[1.5]=1},
      {[false]=1},{['\255']=1}}) do
    failure('encode',j.encode(value))
  end
  failure('encode',j.encode(nil))
  local cycle={};cycle.self=cycle;failure('encode',j.encode(cycle))
  local mt={__index=forbidden,__pairs=forbidden,__len=forbidden,__tostring=forbidden,__eq=forbidden,__tojson=forbidden}
  failure('encode',j.encode(setmetatable({},mt)))
  assert(not pcall(j.array,setmetatable({},mt)))
  assert(not pcall(j.object,setmetatable({},mt)))
  local shared={answer=42};local original={left=shared,right=shared}
  local text=assert(j.encode(original));local round=assert(j.decode(text))
  assert(round.left.answer==42 and round.right.answer==42 and rawequal(original.left,original.right))
  local input={j.null,shared};local array=j.array(input)
  assert(not rawequal(array,input) and array[0]==nil and #array==2 and rawequal(array[2],shared))
  local fresh=j.array();table.insert(fresh,j.null);assert(j.encode(fresh)=='[null]')
  table.remove(fresh);assert(j.encode(fresh)=='[]' and getmetatable(fresh)==nil)
  local array_cycle=j.array();array_cycle[1]=array_cycle
  failure('encode',j.encode(array_cycle))
  local weak=setmetatable({value=j.array()},{__mode='v'})
  collectgarbage('collect');assert(weak.value==nil)
  local object=j.object(original)
  assert(not rawequal(object,original) and rawequal(object.left,shared))
  for _,f in ipairs({j.array,j.object}) do
    assert(select('#',f())==1 and not pcall(f,42) and not pcall(f,{},nil))
  end
  assert(not pcall(j.object,{1}) and not pcall(j.array,{x=1}))
  assert(not pcall(j.encode) and not pcall(j.encode,1,nil))
  assert(not pcall(j.decode) and not pcall(j.decode,{}) and not pcall(j.decode,'{}',nil))
  local deep={}
  for _=1,127 do deep={value=deep} end
  assert(j.encode(deep));failure('encode',j.encode({value=deep}))
  assert(j.decode(string.rep('[',128)..'0'..string.rep(']',128)))
  failure('decode',j.decode(string.rep('[',129)..'0'..string.rep(']',129)))
  failure('decode',j.decode(string.rep('[',1001)..'0'..string.rep(']',1001)))
  local bytes=16*1024*1024
  local boundary=string.rep('a',bytes-2)
  local encoded=assert(j.encode(boundary));assert(#encoded==bytes and #assert(j.decode(encoded))==bytes-2)
  failure('encode',j.encode(boundary..'a'))
  failure('decode',j.decode(encoded..' '))
end)
print, os.exit, io.open, io.write, io.stderr, require, debug =
  output, exit, open, write, stderr, require_before, debug_before
assert(effects==0)
assert(ok,problem)
print('JSON_API: explicit null/containers, strict UTF-8/data boundaries, fixed arity, no callbacks/I/O, limits and round trips')
