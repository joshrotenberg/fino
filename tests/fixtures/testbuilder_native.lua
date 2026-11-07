local chunks = {}
local writer = {write = function(self, text)
    chunks[#chunks + 1] = text
    return self
end}
local root = engine.create()
root:output(writer)
root:failure_output(writer)
root:todo_output(writer)
local parent = root.data
local child
local original
local effects = {}
local function stop()
    local ok, err = pcall(native_stop)
    assert(not ok)
    original = err
    error(err, 0)
end
local ok, caught = pcall(function()
    if phase == 'body' then
        root:subtest('native', function()
            child = root.data
            root:ok(true, 'prior assertion')
            effects[#effects + 1] = 'before'
            stop()
            effects[#effects + 1] = 'after'
        end)
    else
        root:output({write = function(_, text)
            chunks[#chunks + 1] = text
            effects[#effects + 1] = 'before'
            stop()
        end})
        root:ok(false, 'native writer')
        effects[#effects + 1] = 'after'
    end
end)
assert(not ok and rawequal(original, caught))
assert(table.concat(effects, ',') == 'before' and #chunks > 0)
assert(rawequal(parent, root.data))
if phase == 'body' then
    assert(root.child_name == 'native' and root:current_test() == 0 and child.curr_test == 1)
else
    assert(root:current_test() == 1 and root.is_passing)
end
qualified_root = root
return original, caught, root, chunks
