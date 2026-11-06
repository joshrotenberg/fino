-- Pin-specific qualification; no public adapter/runtime loader is assumed.
local newdecoder = assert(loadfile(arg[1]))()
local newencoder = assert(loadfile(arg[2]))()
local decode, encode, null = newdecoder(), newencoder(), {}
local value = decode('[null,{},[],false]',nil,null,true)
assert(value[0]==4 and rawequal(value[1],null) and value[4]==false)
assert(value[2][0]==nil and value[3][0]==0)
assert(encode(value,null)=='[null,{},[],false]')
assert(decode('"\\uD83D\\uDE42"')=='🙂')
for _,text in ipairs({'01','+1','1.','true false','[1,]','{"a":1,}',
                      '/* comment */true','"\\uD800"','"\\uDC00"','"\\x41"',
                      '\239\187\191{}','NaN','[', '{'}) do
  local ok,e=pcall(decode,text,nil,null,true)
  assert(not ok and type(e)=='string',text)
end
assert(decode(' \nfalse\r\t')==false)
local cycle={};cycle.self=cycle
assert(not pcall(encode,cycle,null))
assert(not pcall(encode,0/0,null))
assert(not pcall(encode,math.huge,null))
-- These actual upstream defaults justify adapter shape/UTF-8/number validation.
assert(encode({[1]=1,[3]=3},null)=='[1]')
assert(encode({[1]=1,discarded='field'},null)=='[1]')
assert(decode('"\255"')=='\255')
assert(encode('\255',null)=='"\255"')
assert(decode('1e309')==math.huge)
assert(decode('{"same":1,"same":2}').same==2)
assert(decode('1e-9999')==0)
print('JSON_ENGINE: strict grammar, explicit null/containers; adapter required for shape, UTF-8 and numeric boundaries')
