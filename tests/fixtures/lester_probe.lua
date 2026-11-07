-- Immutable upstream compatibility evidence, isolated in an external process.
local library, summary_path, mode = ...
package.path = library:gsub('lester.lua$', '?.lua')
package.cpath = ''
local original_exit, original_print = os.exit, print
local globals = {}
for key, value in pairs(_G) do globals[key] = value end
local lester = require('lester')
assert(os.exit == original_exit and print == original_print)
for key, value in pairs(_G) do assert(globals[key] == value, key) end
for key, value in pairs(globals) do assert(_G[key] == value, key) end
assert(rawequal(require('lester'), lester))
lester.color, lester.utf8term, lester.filter = false, false, ''
lester.stop_on_fail = false
lester.quiet = mode ~= 'default'
lester.show_traceback = mode ~= 'no-trace'
lester.show_error = true
local summary = assert(loadfile(summary_path))()
local effects = {}
local corrected = false
local function suite()
    lester.describe('summary', function()
        lester.it('empty', function()
            effects[#effects + 1] = 'empty'
            lester.expect.equal(summary.count('', 'empty').lines, 0)
        end)
        lester.it('lines', function()
            effects[#effects + 1] = 'lines'
            lester.expect.equal(summary.count('one\ntwo', 'lines').lines, corrected and 2 or 99)
        end)
        lester.it('unicode', function()
            effects[#effects + 1] = 'unicode'
            lester.expect.equal(summary.count('café\n', 'unicode').bytes, 6)
        end)
    end)
end
if mode == 'pass-exit' then
    corrected = true
    suite()
    assert(lester.report())
    print('BEFORE_LESTER_EXIT')
    lester.exit()
    print('AFTER_LESTER_EXIT')
    return
end
local ok, err = pcall(suite)
if debug == nil then
    assert(not ok and type(err) == 'string' and err:find('debug', 1, true))
    assert(table.concat(effects, ',') == 'empty,lines')
    print('\nRAW_LESTER_FAILURE missing-debug')
else
    assert(ok and table.concat(effects, ',') == 'empty,lines,unicode')
    print('\nRAW_LESTER_FAILURE assertion-retained')
end
assert(not lester.report())
if mode == 'fail-exit' then
    print('BEFORE_LESTER_EXIT')
    lester.exit()
    print('AFTER_LESTER_EXIT')
    return
end
-- A fresh module gives a fresh private counter/hook state after failure.
package.loaded.lester = nil
lester = require('lester')
lester.color, lester.utf8term, lester.quiet = false, false, true
lester.show_traceback, lester.show_error = false, false
lester.filter, lester.stop_on_fail = '', false
corrected = true
effects = {}
suite()
assert(table.concat(effects, ',') == 'empty,lines,unicode')
assert(select('#', lester.it('empty-result', function() end)) == 0)
assert(lester.report())
local selected = 0
lester.filter = 'selected$'
lester.describe('selection', function()
    lester.it('ignored', function() error('FILTER_IGNORED') end)
    lester.it('selected', function() selected = selected + 1 end)
    lester.it('disabled-selected', function() error('DISABLED_RAN') end, false)
end)
assert(selected == 1 and lester.report())
local stringified = 0
local marker = setmetatable({}, {__tostring = function()
    stringified = stringified + 1
    return 'ORIGINAL_OBJECT'
end})
for _, unexpected in ipairs({marker, 'ORIGINAL_STRING'}) do
    package.loaded.lester = nil
    lester = require('lester')
    lester.color, lester.utf8term, lester.quiet = false, false, true
    lester.show_traceback, lester.show_error = false, false
    lester.filter, lester.stop_on_fail = '', false
    local called, failure = pcall(lester.it, 'unexpected', function() error(unexpected, 0) end)
    if debug == nil then
        assert(not called and type(failure) == 'string' and failure:find('debug', 1, true))
    else
        assert(called and failure == nil)
    end
    assert(not lester.report())
end
assert(stringified == 1)
print('LESTER_RAW_PASS ' .. _VERSION)
