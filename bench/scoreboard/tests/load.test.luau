--!strict
-- How busy the machine was while a cell was measured.
local load = require("../lib/load")
local support = require("./support")
local test = require("@fino/test")

local near = support.near

local function in_turn(values: {number}): () -> number
    local at = 0
    return function()
        at += 1
        return assert(values[at], "asked too often")
    end
end

return {
    ["a cell's summary"] = function()
        local quiet = load.summary({load_average_max = 0.5, elapsed = 10, busy = 10.4, own = 10}, 4)
        near(quiet.others_cores, 0.04)
        test.equal(quiet.busy, false)
        local loud = load.summary({load_average_max = 3, elapsed = 10, busy = 30, own = 10}, 4)
        near(loud.others_cores, 2)
        test.equal(loud.busy, true)
        local edge = load.summary({load_average_max = 3, elapsed = 10, busy = 20, own = 10}, 4)
        test.equal(edge.busy, false) -- a quarter of the cores is not above a quarter
        local short = load.summary({load_average_max = 3, elapsed = 0.05, busy = 0.4, own = 0}, 4)
        test.equal(short.others_cores, nil) -- too short to tell
        test.equal(short.busy, false)
        local unknown = load.summary({load_average_max = 3, elapsed = 10}, 4) -- no /proc/stat
        test.equal(unknown.others_cores, nil)
        test.equal(unknown.busy, false)
        test.equal(unknown.load_average_max, 3)
        test.equal(load.summary({load_average_max = 1, elapsed = 1, busy = 1, own = 1.02}, 4).others_cores, 0)
    end,

    ["watch samples before and after and adds up per cell"] = function()
        local watcher = load.new({
            load_average = in_turn({0.3, 0.4, 8.4, 2, 1}),
            busy = in_turn({100, 103, 200, 209}),
            own = in_turn({10, 12, 20, 21}),
            clock = in_turn({0, 2, 5, 7}),
        })
        local one: {[string]: load.Seen}, other: {[string]: load.Seen} = {}, {}
        test.equal(load.watch(watcher, {one, other}, "lune", function() return "result" end), "result")
        load.watch(watcher, {one}, "lune", function() end)
        test.equal(watcher.load_average_max, 8.4)
        test.equal(watcher.samples, 5)
        support.same(one.lune, {load_average_max = 8.4, elapsed = 4, busy = 12, own = 3})
        support.same(other.lune, {load_average_max = 8.4, elapsed = 2, busy = 3, own = 2})
        near(load.summary(one.lune, 4).others_cores, 2.25)
    end,

    ["this machine can be read"] = function(ctx)
        local readings = load.readings(ctx)
        local busy = readings.busy()
        assert(busy == nil or busy > 0)
        assert(readings.own() >= 0)
        assert(readings.load_average() >= 0)
        assert(readings.clock() >= 0)
    end,
}
