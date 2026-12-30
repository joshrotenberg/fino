#!/bin/bash
# Run the reference example many times, some at once.
fino=$1 count=$2 jobs=$3
cat > /tmp/size.luau <<'L'
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)
local lost, count = 0, 200
for _ = 1, count do
    task.scope(ctx, function(scope)
        local terminal = process.spawn_pty(ctx, scope, {"stty", "size"}, {rows = 30, columns = 100})
        local output = ""
        for chunk in terminal.read do output ..= chunk end
        if string.match(output, "%d+ %d+") ~= "30 100" then
            lost += 1
            print("lost", string.format("%q", output), terminal.wait().status)
        end
    end)
end
print("lost in total", lost)
L
seq "$count" | xargs -P "$jobs" -I{} "$fino" /tmp/size.luau | sort | uniq -c
