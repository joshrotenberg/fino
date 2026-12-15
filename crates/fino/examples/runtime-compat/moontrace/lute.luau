--!strict
local vm = require("@lute/vm")
local caller = require("./caller")
local worker = vm.create("./worker")

caller.run(worker.renderTile)
