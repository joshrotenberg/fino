--!strict
type Callback = () -> ()

return function(
    spawn: (Callback) -> unknown,
    defer: (Callback) -> unknown,
    delay: (number, Callback) -> (() -> ()),
    wait: (number) -> number
)
    local spawned, deferred, delayed, cancelled = false, false, false, false
    spawn(function()
        spawned = true
    end)
    assert(spawned, "spawn did not run immediately")
    defer(function()
        deferred = true
    end)
    assert(not deferred, "deferred callback ran before the caller yielded")
    delay(0.01, function()
        delayed = true
    end)
    assert(not delayed, "delayed callback ran before the caller yielded")
    local cancel = delay(0.02, function()
        cancelled = true
    end)
    cancel()
    local elapsed = wait(0.12)
    assert(elapsed >= 0.12, "wait returned before the requested duration")
    assert(deferred and delayed and not cancelled, "expected deferred work, a live timer, and a cancelled timer")
    print("scheduler: immediate spawn, deferred callback, timer, elapsed wait, cancellation")
end
