local library, summary_path, mode = ...
package.path = library .. '/?.lua'
package.cpath = ''
if mode == 'buffer' then
    io.stdout:setvbuf('full', 8192)
    require('Test.Builder')
    io.write('BUFFER_READY')
    io.stderr:write('LOADED\n')
    io.stderr:flush()
    assert(io.read(1) == 'x')
    io.flush()
    return
end
local original_exit, original_print = os.exit, print
local globals = {}
for key, value in pairs(_G) do globals[key] = value end
local engine = require('Test.Builder')
assert(os.exit == original_exit and print == original_print)
for key, value in pairs(_G) do assert(globals[key] == value, key) end
assert(rawequal(require('Test.Builder'), engine))
local function create()
    local chunks = {}
    local writer = {write = function(self, text)
        chunks[#chunks + 1] = text
        return self
    end}
    local test = engine.create()
    test:output(writer)
    test:failure_output(writer)
    test:todo_output(writer)
    return test, chunks
end
if mode == 'exit' then
    local test = create()
    print('BEFORE_BUILDER_EXIT')
    test:BAIL_OUT('explicit raw capability')
    print('AFTER_BUILDER_EXIT')
    return
end
local summary = assert(loadfile(summary_path))()
local corrected = false
local effects = {}
local cases = {
    {'empty', function(t)
        t:ok(summary.count('', 'empty').lines == 0, 'empty lines')
    end},
    {'lines', function(t)
        local expected = corrected and 2 or 99
        t:ok(summary.count('one\ntwo', 'lines').lines == expected, 'line count')
    end},
    {'unicode', function(t)
        t:ok(summary.count('café\n', 'unicode').bytes == 6, 'byte count')
    end},
    {'trailing', function(t)
        t:ok(summary.count('one\ntwo\n', 'trailing').lines == 2, 'trailing newline')
    end},
    {'invalid', function(t)
        local ok, err = pcall(summary.count, false, 'bad')
        t:ok(not ok and err:find('summary.count expects text', 1, true) ~= nil, 'invalid input')
    end},
}
local function suite()
    local test, chunks = create()
    local parent = test.data
    local children = {}
    for _, case in ipairs(cases) do
        test:subtest(case[1], function()
            effects[#effects + 1] = case[1]
            children[#children + 1] = test.data
            case[2](test)
        end)
        assert(rawequal(parent, test.data))
    end
    test:done_testing()
    assert(test:current_test() == 5 and test.expected_tests == 5)
    return test, chunks, children
end
local failed, text, children = suite()
assert(not failed.is_passing and not children[2].is_passing)
assert(table.concat(text):find('not ok 2 - lines', 1, true))
assert(table.concat(effects, ',') == 'empty,lines,unicode,trailing,invalid')
assert(failed.data.curr_test == 5 and children[2].curr_test == 1)
children[2].curr_test = 7
assert(children[2].curr_test == 7 and failed:current_test() == 5)
corrected = true
local passed, passing_text = suite()
assert(passed ~= failed and passed.data ~= failed.data)
assert(passed.is_passing and not failed.is_passing and #effects == 10)
assert(not table.concat(passing_text):find('not ok', 1, true))
local marker = setmetatable({}, {__tostring = function() error('UNEXPECTED_COERCION') end})
for _, item in ipairs({{value = marker}, {value = 'UNEXPECTED_STRING'}, {value = false}, {}}) do
    local _, native = pcall(error, item.value, 0)
    local test = create()
    local parent = test.data
    local child
    local after = false
    local ok, err = pcall(function()
        test:subtest('unexpected', function()
            child = test.data
            test:ok(true, 'prior effect')
            error(item.value, 0)
        end)
        after = true
    end)
    assert(not ok and rawequal(err, native) and not after)
    assert(rawequal(test.data, parent) and child.curr_test == 1)
    assert(test.child_name == 'unexpected' and test:current_test() == 0)
end
local partial, chunks = create()
local sink = {write = function(_, text)
    chunks[#chunks + 1] = text
    error(marker, 0)
end}
partial:output(sink)
local ok, err = pcall(partial.ok, partial, false, 'partial')
assert(not ok and rawequal(err, marker))
assert(partial:current_test() == 1 and partial.is_passing and #chunks == 1)
-- Raw file-like nil/error returns are ignored upstream. The selected caller
-- uses an owned capture writer that returns itself or raises on failure.
local unchecked = create()
unchecked:output({write = function() return nil, 'WRITE_FAILED' end})
assert(pcall(unchecked.ok, unchecked, true, 'unchecked'))
assert(unchecked:current_test() == 1)
print('BUILDER_QUALIFIED ' .. _VERSION .. ' failed=1 corrected=5 identity=true output=captured')
