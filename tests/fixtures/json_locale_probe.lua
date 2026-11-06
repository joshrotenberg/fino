-- This runs only in a separate process: numeric locale is process-global.
local j=require('fino.json')
local original=os.setlocale(nil,'numeric')
local exercised=false
for _,locale in ipairs({'de_DE.UTF-8','fr_FR.UTF-8','de_DE','fr_FR'}) do
  if os.setlocale(locale,'numeric') and tostring(0.5)~='0.5' then
    local value,failure=j.decode('1.5')
    assert(value==nil and failure.kind=='decode' and failure.message:find('numeric locale',1,true))
    local text,encoding=j.encode(1.5)
    assert(text==nil and encoding.kind=='encode' and encoding.message:find('numeric locale',1,true))
    assert(tostring(0.5)~='0.5') -- the library did not change the caller's locale
    exercised=true
    break
  end
end
assert(os.setlocale(original,'numeric'))
assert(j.decode('1.5')==1.5)
print('JSON_LOCALE: dot-decimal recovery; comma locale '..(exercised and 'exercised' or 'unavailable'))
