--!strict
-- fino: script
-- A run whose only group swallows Ctrl-C, for scoreboard.test.luau to
-- interrupt. The argument is a directory with a manifest and a cache. There is
-- no Fino column: hashing its binary again would raise the interrupt too.
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("../lib/ordered-json")
local results = require("../lib/results")
local scoreboard = require("../scoreboard")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local directory = argv[1]

scoreboard.carry_out(ctx, {
    settings = results.settings_from({quick = true}),
    manifest = json.decode(fs.read(ctx, `{directory}/manifest.json`)),
    selection = {fino = {}},
    groups = {{id = "tasks", title = "Tasks", about = "about", run = function()
        fs.write(ctx, `{directory}/ready`, "")
        pcall(task.scope, ctx, function(scope: task.Scope)
            scope.wait(60)
        end)
    end}},
    asked = {"tasks"}, out = `{directory}/out`, cache = `{directory}/cache`, offline = true, keep_work = false,
})
