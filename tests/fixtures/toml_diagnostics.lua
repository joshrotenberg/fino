-- Real engine/adapter cases, shared by public embedding and relocated hosts.
local toml = require('fino.toml')
local engine = require('fino._tinytoml')
assert(engine._FINO_COMPAT == 'bounded-errors-5')
local cases = 0
local function failure(text, line)
  local returns = table.pack(toml.decode(text))
  assert(returns.n == 2)
  local value, problem = returns[1], returns[2]
  assert(value == nil and problem.kind == 'decode' and problem.line == line)
  assert(type(problem.message) == 'string' and #problem.message <= 4096)
  for key in pairs(problem) do assert(key == 'kind' or key == 'line' or key == 'message') end
  cases = cases + 1
  return problem.message
end
local function excerpt(message)
  return assert(message:match(' | (.-)\n\n'))
end

local short = failure('ok=1\nbad=word', 2)
assert(short == "\n\nIn 'string input', line 2:\n\n  2 | bad=word\n\n" ..
  "Unable to determine type of value for: 'word'\n\n" ..
  'See https://toml.io/en/v1.1.0#keyvalue-pair for more details')
for _,size in ipairs({159, 160, 161}) do
  local body = 'x=' .. string.rep('a', size - 2)
  for _,ending in ipairs({'', '\n', '\r\n'}) do
    local message = failure(body .. ending, 1)
    local source = body .. (ending == '\r\n' and '\r' or '')
    local expected = source:sub(1,160):gsub('\r', '\\x0d')
    if #source > 160 then expected = expected .. '...' end
    assert(excerpt(message) == expected)
  end
end
for _,count in ipairs({160, 161}) do
  local message = failure(string.rep(string.char(1), count), 1)
  assert(excerpt(message) == string.rep('\\x01', 160) .. (count > 160 and '...' or ''))
end
for _,count in ipairs({156,157}) do
  local message = failure('x=' .. string.rep('a', count) .. 'éz', 1)
  local expected = 'x=' .. string.rep('a',count) .. (count == 156 and 'é' or '') .. '...'
  assert(excerpt(message) == expected and utf8.len(excerpt(message)))
end
local message = failure('x=' .. string.rep('a',79) .. 'éz',1)
assert(message:find("for: '" .. string.rep('a',79) .. "...'",1,true))
local late = failure(string.rep(' ',200) .. 'x=word',1)
assert(excerpt(late) == string.rep(' ',160) .. '...')
assert(failure('ok=1\r\nx=word\r\n',2):find('line 2:',1,true))

local key = string.rep('k',1000)
for _,case in ipairs({
  {key .. '=1\n[' .. key .. '.child]',2,'Cannot override previously definied value'},
  {key .. '=1\n' .. key .. '.child=2',2,'Cannot override existing value'},
  {'[a.' .. key .. ']\nx=1\n[a]\n' .. key .. '.child=2',4,'Cannot override existing table'},
  {'[[a.' .. key .. ']]\nx=1\n[a]\n' .. key .. '.child=2',4,'Cannot override existing array'},
  {key .. '=1\n' .. key .. '=2',2,'Cannot override previously defined key'},
}) do
  local text = failure(case[1],case[2])
  local prose = assert(text:match(' | [^\n]*\n\n(.*)'))
  assert(prose:find(case[3],1,true)==1)
  assert(prose:find(string.rep('k',80)..'...',1,true))
  assert(not prose:find(string.rep('k',81),1,true))
end
local path = table.concat({'""', '""', '""'},'.')
assert(toml.decode(path .. '=1'))
local deep = string.rep('"".',200) .. 'leaf'
failure('""=1\n' .. deep .. '=2',2)

local slash = string.char(92)
for _,source in ipairs({',', ' ,', '\n,\n', 'x="'..slash,
                        'x="'..slash..string.rep("'",24)}) do
  local ok, thrown = pcall(toml.decode, source)
  assert(not ok and type(thrown) == 'string')
  assert(thrown:find("bad argument #1 to 'sub'",1,true) or
         thrown:find('concatenate a nil value',1,true))
end
for _,count in ipairs({0,24}) do
  local message = failure('x="'..slash..string.rep("'",count)..'é',1)
  assert(not utf8.len(message)) -- existing one-byte escape echo stays byte-oriented
  assert(message:find(slash..string.rep("'",count)..string.char(0xc3).."'",1,true))
end
failure(string.rep(',',1000)..'found=1',1)
failure('x="'..slash..string.rep("'",1000)..'q',1)

-- The same assembled string reaches the private marker callback exactly once.
local marker, observed, calls = {}, nil, 0
local ok, thrown = pcall(engine.parse, 'x=word', {load_from_string=true,
  failure=function(text,line)
    calls=calls+1;observed=text;assert(line==1);error(marker,0)
  end})
assert(not ok and rawequal(thrown,marker) and calls==1)
assert(observed==failure('x=word',1))
local ok, raw = pcall(engine.parse,'x=word',{load_from_string=true})
assert(not ok and raw:find(observed,1,true))
local ok, temporal = pcall(engine.temporal,'date-local','2023-02-29',function(text,line)
  assert(line==nil and not text:find('In ',1,true) and #text<=4096);error(marker,0)
end)
assert(not ok and rawequal(temporal,marker))

-- For these error paths, parser token captures remain native find results.
-- Diagnostic slices and source escaping have separate fixed bounds.
local sub, find, gsub, concat = string.sub, string.find, string.gsub, table.concat
local source_slices, source_searches, escapes, path_joins = 0,0,0,0
local bare_scans, escape_scans = 0,0
string.sub = function(text,first,last)
  local result = sub(text,first,last)
  if #text > 4096 then assert(#result<=1024);source_slices=source_slices+1 end
  return result
end
string.find = function(text,pattern,first,plain)
  assert(pattern ~= '.-\n' and pattern ~= '(.-[^\'"])')
  if pattern=='\n' and plain then assert(#text<=162);source_searches=source_searches+1 end
  if pattern=='[^ #\r\n,]' or pattern=='[^\'"]' then
    if pattern=='[^ #\r\n,]' then bare_scans=bare_scans+1 else escape_scans=escape_scans+1 end
    local result=table.pack(find(text,pattern,first,plain))
    assert(result.n<=2) -- locator returns positions, with no full-token capture
    return table.unpack(result,1,result.n)
  end
  if pattern=='^[^ #\r\n,]+' then assert(#text<=81) end
  return find(text,pattern,first,plain)
end
string.gsub = function(text,pattern,replacement,...)
  if pattern=='[%z\001-\008\011-\031\127]' then assert(#text<=163);escapes=escapes+1 end
  return gsub(text,pattern,replacement,...)
end
table.concat = function(parts,separator,...)
  if parts[1]=='\n\nIn \'' then
    local bytes=0
    for _,part in ipairs(parts) do bytes=bytes+#tostring(part) end
    assert(bytes<=4096)
  elseif parts[2]=='.' then
    local bytes=0
    for _,part in ipairs(parts) do bytes=bytes+#part end
    assert(#parts<=161 and bytes<=83);path_joins=path_joins+1
  end
  return concat(parts,separator,...)
end
local measured_ok, measured_error = pcall(function()
  failure('x='..string.rep('a',8192),1)
  failure('a.b=1\na.b.c=2',2)
  failure(string.rep(',',8192)..'found=1',1)
  failure('x="'..slash..string.rep("'",8192)..'q',1)
end)
string.sub,string.find,string.gsub,table.concat=sub,find,gsub,concat
assert(measured_ok,measured_error)
assert(source_slices>0 and source_searches==4 and escapes==4 and path_joins>0)
assert(bare_scans==1 and escape_scans==1)

-- Unexpected formatter errors keep the actual host error value, including nil.
local hostile = setmetatable({}, {__tostring=function() error('STRINGIFIED',0) end})
local injected = table.pack(hostile, 'Unable to determine type of value', false, nil)
for _,phase in ipairs({'prefix','source','escape','path'}) do
  for index=1,injected.n do
    local value, effects = injected[index], 0
    local _,expected = pcall(error,value,0)
    local function stop() effects=effects+1;error(value,0) end
    string.sub=function(text,first,last)
      if phase=='prefix' and #text==2048 and first==1 and last==80 then stop() end
      if phase=='source' and #text>1000 and last and last-first+1==162 then stop() end
      return sub(text,first,last)
    end
    string.gsub=function(text,pattern,replacement,...)
      if phase=='escape' and pattern=='[%z\001-\008\011-\031\127]' then stop() end
      return gsub(text,pattern,replacement,...)
    end
    table.concat=function(parts,...)
      if phase=='path' and parts[2]=='.' then stop() end
      return concat(parts,...)
    end
    local source = phase=='path' and 'a.b=1\na.b.c=2' or 'x='..string.rep('a',2048)
    local ok,observed=pcall(toml.decode,source)
    string.sub,string.gsub,table.concat=sub,gsub,concat
    assert(not ok and rawequal(observed,expected) and effects==1)
    assert(toml.decode('x=1').x==1)
  end
end

if arg and arg[1]=='large' then
  for _,size in ipairs({2*1024*1024,16*1024*1024-2}) do
    local text='x='..string.rep('a',size)
    failure(text,1)
    if #text<16*1024*1024 then failure(text..'\n',1) end
  end
  for _,source in ipairs({string.rep(',',2*1024*1024),
      'x="'..slash..string.rep("'",2*1024*1024)}) do
    local ok,thrown=pcall(toml.decode,source)
    assert(not ok and type(thrown)=='string')
  end
end
assert(toml.decode('x=1').x==1)
print('TOML_DIAGNOSTICS\t'..cases..'\t'.._VERSION)
