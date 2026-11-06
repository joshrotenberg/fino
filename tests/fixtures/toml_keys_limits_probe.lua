-- Private engine only: key validity and pre-parser byte limits.
local path=assert(arg[1])
local engine=assert(loadfile(path))()
local keys=assert(loadfile(assert(arg[2])))()
local checks=0
local function check(value,label) assert(value,label); checks=checks+1 end
local function parse(text,limit)
  return engine.parse(text,{load_from_string=true,max_filesize=limit})
end
-- Capture an instrumented scanner at module load, then restore host functions.
local original_byte=string.byte
local scanning,calls,marker=false,0,{}
string.byte=function(...)
  if scanning then calls=calls+1; error(marker,0) end
  return original_byte(...)
end
local instrumented=assert(loadfile(path))()
string.byte=original_byte
local open=io.open
io.open=function() error('STRING_CODEC_MUST_NOT_READ_FILES') end
local emitted
local ok,failure=pcall(function()
  local object=engine.object()
  for index,key in ipairs(keys) do object[key]=index end
  local doc=engine.object({direct=object, values=engine.array({object}),
    deeper=engine.array({engine.array({object})})})
  -- Same key serializer for document paths and inline object keys.
  for _=1,3 do
    local text=engine.encode(doc)
    local again=parse(text)
    for _,value in ipairs({again.direct,again.values[1],again.deeper[1][1]}) do
      local count=0
      for key,item in next,value do count=count+1; check(object[key]==item,'extra or changed key') end
      check(count==#keys,'missing key')
      for index,key in ipairs(keys) do check(value[key]==index,'key/value changed') end
    end
    doc=again
  end
  for _,key in ipairs(keys) do
    local text=engine.encode({[key]=engine.object({[key]=engine.array({engine.object({[key]=false})})})})
    check(parse(text)[key][key][1][key]==false,'nested header key changed')
  end
  for _,bad in ipairs({string.char(255),string.char(192,128),string.char(237,160,128)}) do
    check(not pcall(engine.encode,{value={{[bad]=1}}}),'invalid UTF-8 inline key accepted')
  end
  local format=string.format
  string.format=function() error(marker,0) end
  local success,err=pcall(engine.encode,{value={{[string.char(1)]=1}}})
  string.format=format
  check(not success and rawequal(err,marker),'inline-key serializer error identity')
  check(engine.kind(parse('',0))=='object','empty input at zero limit')
  local text='x="café"'
  check(parse(text,#text).x=='café','exact byte boundary')
  check(parse(text,#text+1).x=='café','below boundary')
  success,err=pcall(parse,text,#text-1)
  check(not success and err:find('exceeds max_filesize byte limit',1,true),'byte overrun')
  check(not pcall(parse,' ',0),'nonempty at zero limit')
  for _,limit in ipairs({-1,0.5,math.huge,-math.huge,0/0,'10',{},false}) do
    check(not pcall(parse,'',limit),'invalid size option accepted')
  end
  scanning=true
  success,err=pcall(instrumented.parse,string.char(255)..'x',
    {load_from_string=true,max_filesize=1})
  check(not success and type(err)=='string' and err:find('exceeds max_filesize',1,true)
    and calls==0,'oversize must fail before UTF-8/scanner')
  success,err=pcall(instrumented.parse,'x=1',{load_from_string=true,max_filesize=3})
  check(not success and rawequal(err,marker) and calls>0,'within-limit unexpected error identity')
  scanning=false
  check(parse('x=1',3).x==1,'recovery after size/error')
  -- Exercise the selected future adapter boundary without changing raw default.
  local limit=16*1024*1024
  local large='#'..string.rep('a',limit-1)
  check(engine.kind(parse(large,limit))=='object','16 MiB exact boundary')
  success,err=pcall(parse,large..'a',limit)
  check(not success and err:find('exceeds max_filesize',1,true),'16 MiB plus one')
  emitted=engine.encode(doc)
end)
io.open=open
if not ok then error(failure,0) end
print('TOML_KEYS_LIMITS\t'.._VERSION..'\tkeys='..#keys..'\tchecks='..checks)
print(emitted)
