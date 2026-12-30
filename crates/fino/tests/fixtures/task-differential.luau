--!strict
-- A random program for one task module, and everything it did.
--
-- `run(task, seed, standard)` drives scopes of `task` with choices drawn from
-- `seed` and returns a transcript: every step a task took, every value the
-- scheduler returned, every call it made to its clock and its event host, and
-- how each scope ended. Two schedulers that agree produce the same transcript
-- for the same seed. The choices are drawn as the program runs, so the first
-- difference in scheduling changes everything after it.
--
-- With `standard` set the scope runs on the context it is given, which is the
-- standard one: real time, so only waits of no duration, and no times in the
-- transcript.

type Entry = {handles: {any}, scope: any}

local function run(task: any, seed: number, standard: any, collect: (string) -> any, always: boolean): string
    local state = seed % 2147483647 + 1
    local function rand(limit: number): number
        state = (state * 48271) % 2147483647
        return state % limit
    end

    local log: {string} = {}
    local function show(value: any): string
        local kind = type(value)
        if kind == "number" then
            return string.format("%.17g", value)
        elseif kind == "string" or kind == "boolean" or kind == "nil" then
            return tostring(value)
        end
        return "<" .. kind .. ">"
    end
    -- Some programs collect at every step, so a scheduler that let go of a
    -- coroutine it still uses finds it gone.
    local collects = rand(8) == 0 or always
    local function note(...: any)
        local parts = table.pack(...)
        for index = 1, parts.n do
            parts[index] = show(parts[index])
        end
        table.insert(log, table.concat(parts, " "))
        if collects then
            -- From another coroutine, so nothing keeps this one but whoever
            -- resumed it.
            coroutine.wrap(collect)("collect")
        end
    end
    -- An error with its traceback, without line numbers in the task module
    -- and without that module's own frames, which a native scheduler lacks.
    local function brief(failure: any): string
        if type(failure) ~= "string" then
            return "<" .. type(failure) .. ">"
        end
        local text = string.gsub(failure, "@fino/task%.luau:%d+", "@fino/task.luau:N")
        text = string.gsub(text, "\t?@fino/task%.luau:N[^\n:]*\n", "")
        text = string.gsub(text, "\t?%[C%]: in function 'gsub'\n", "")
        return (string.gsub(text, "\n", " | "))
    end

    local time = 0
    -- Some programs see the clock move at every reading, which shows how
    -- often and where each scheduler reads it.
    local tick = if rand(3) == 0 then 1 / 1024 else 0
    local withEvents = rand(2) == 0
    local hostFaults = rand(4) == 0
    -- Some hosts yield to whatever runs the script while they wait.
    local hostYields = rand(4) == 0
    -- Some hosts do in the middle of a scheduler's step what only a task may.
    local unruly = rand(3) == 0
    local budget = if rand(50) == 0 then 600 else 40 + rand(40)
    local nextId = 0
    local scopes: {Entry} = {}
    local threads: {[number]: thread} = {}
    -- A raised value that is not a string reaches whoever catches it as it is.
    local problems = table.pack({}, 42, false, newproxy(), buffer.create(1), coroutine.create(print), print, nil)
    local problem: any = problems[rand(problems.n) + 1]

    type Event = {id: number, proxy: any, fired: boolean, waiters: {number}}
    local events: {Event} = {}
    local byProxy: {[any]: Event} = {}
    for id = 1, 3 do
        local event = {id = id, proxy = newproxy(), fired = false, waiters = {}}
        events[id] = event
        byProxy[event.proxy] = event
    end
    local woken: {number} = {}
    local function notify(event: Event)
        if #event.waiters == 0 then
            event.fired = true
        else
            table.insert(woken, table.remove(event.waiters, 1) :: number)
        end
    end

    local body

    -- What a host may do to a scope while the scheduler waits on it.
    local function hostAction(where: string)
        if not hostFaults or #scopes == 0 then
            return
        end
        local entry = scopes[rand(#scopes) + 1]
        local choice = rand(24)
        if choice == 0 and #entry.handles > 0 then
            local index = rand(#entry.handles) + 1
            note(where, "host cancels", index, entry.handles[index].cancel())
        elseif choice == 1 then
            note(where, "host cancels scope", entry.scope.cancel())
        elseif choice == 2 and budget > 0 then
            local ok, failure = pcall(entry.scope.spawn, body(entry, 3))
            note(where, "host spawned", ok, if ok then "" else brief(failure))
        elseif choice == 3 then
            note(where, "host fails")
            error("host clock failed")
        elseif choice == 4 then
            notify(events[rand(#events) + 1])
        end
    end

    -- `duration` belongs to the tasks, further down.
    local duration: () -> number
    local function misbehave(where: string, chance: number)
        if not unruly or #scopes == 0 or rand(chance) ~= 0 then
            return
        end
        local entry = scopes[rand(#scopes) + 1]
        local choice = rand(9)
        if choice < 3 then
            local seconds = duration()
            local current = if rand(4) == 0 then entry.scope else task.current_scope()
            note(where, "host waits", current ~= nil, coroutine.isyieldable(), seconds)
            if current then
                note(where, "host waited", current.wait(seconds))
            end
        elseif choice == 3 then
            note(where, "host yields a value", coroutine.isyieldable())
            note(where, "host came back", coroutine.yield("unruly"))
        elseif choice == 4 then
            note(where, "host raises")
            error(problem, 0)
        elseif choice == 5 and #entry.handles > 0 then
            local index = rand(#entry.handles) + 1
            note(where, "host cancels too", index)
            note(where, "host cancelled", entry.handles[index].cancel())
        elseif choice == 6 and budget > 0 then
            note(where, "host spawns too")
            local ok, failure = pcall(entry.scope.spawn, body(entry, 3))
            note(where, "host spawned too", ok, if ok then "" else brief(failure))
        elseif choice == 7 and rand(4) == 0 then
            note(where, "host cancels a scope", entry.scope.cancel())
        elseif choice == 8 then
            local ok, failure = pcall(entry.scope.wait, 1)
            note(where, "host tries to wait", ok, if ok then "" else brief(failure))
        end
    end

    local function pause()
        if hostYields and rand(2) == 0 then
            note("host yields", coroutine.isyieldable())
            coroutine.yield("host")
        end
    end

    local function now()
        time += tick
        note("now", time)
        if hostFaults and rand(300) == 0 then
            error("host clock has no time")
        end
        misbehave("now", 40)
        return time
    end
    local function laterNow()
        time += tick
        note("now, replaced", time)
        return time
    end
    local clock: any = {
        now = now,
        wait_until = function(deadline: number)
            note("wait_until", deadline)
            pause()
            hostAction("wait_until")
            misbehave("wait_until", 6)
            if hostFaults and rand(20) == 0 then
                note("wait_until returns early")
                return
            end
            if deadline > time then
                time = deadline
            end
        end,
    }
    if withEvents then
        clock.with_resources = function(run: (any) -> any)
            return run({})
        end
        clock.events = {
            arm = function(_owner, proxy, slot: number): boolean
                local event = byProxy[proxy]
                note("arm", event.id, slot)
                hostAction("arm")
                misbehave("arm", 5)
                if event.fired then
                    event.fired = false
                    return true
                end
                table.insert(event.waiters, slot)
                return false
            end,
            disarm = function(_owner, proxy, slot: number)
                local event = byProxy[proxy]
                note("disarm", event.id, slot)
                misbehave("disarm", 2)
                local index = table.find(event.waiters, slot)
                if index then
                    table.remove(event.waiters, index)
                else
                    notify(event)
                end
            end,
            pass = function(proxy)
                local event = byProxy[proxy]
                note("pass", event.id)
                misbehave("pass", 2)
                notify(event)
            end,
            wait = function(_owner, deadline: number?, fired: {number}): number
                note("host wait", deadline)
                pause()
                hostAction("host wait")
                misbehave("host wait", 8)
                if #woken == 0 then
                    if deadline == nil then
                        -- Only an event can make progress, so one fires.
                        for _, event in events do
                            if #event.waiters > 0 then
                                notify(event)
                                break
                            end
                        end
                        if #woken == 0 then
                            error("the host has nothing to wait for")
                        end
                    elseif deadline > time then
                        time = deadline
                    end
                end
                local count = #woken
                for index, slot in woken do
                    fired[index] = slot
                end
                table.clear(woken)
                return count
            end,
        }
    end
    local ctx: any = if standard then standard else {task = clock}

    local durations = {0, 0, 0, 1, 2, 0.5, 3, 0.25, 0.005, 7}
    function duration(): number
        if standard then
            return 0
        end
        return durations[rand(#durations) + 1]
    end
    local function elapsed(value: any): any
        if standard and type(value) == "number" then
            return if value >= 0 then "some" else "negative"
        end
        return value
    end

    local function cleanup(entry: Entry, depth: number, id: number, event: Event): () -> ()
        local scope = entry.scope
        return function()
            note(id, "abandoned", event.id)
            local ending = rand(8)
            if ending == 0 then
                note(id, "cleanup waits")
                note(id, "cleanup waited", scope.wait(duration()))
            elseif ending == 1 then
                error("cleanup of " .. id .. " failed")
            elseif ending == 2 and #entry.handles > 0 then
                local index = rand(#entry.handles) + 1
                note(id, "cleanup cancels", index, entry.handles[index].cancel())
            elseif ending == 3 and budget > 0 then
                scope.defer(body(entry, depth + 1))
            end
        end
    end

    -- One task cancels another that waits for the same event, before the
    -- event fires, or after it has chosen both.
    local function rivals(entry: Entry, depth: number, id: number)
        local scope = entry.scope
        local event = events[rand(#events) + 1]
        local victim
        local tries = 1 + rand(2)
        local function strike()
            for _ = 1, tries do
                local ok, result = pcall(victim.cancel)
                note(id, "strikes", ok, if ok then result else brief(result))
            end
        end
        budget -= 2
        scope.spawn(function()
            note(id, "rival awoke", (scope.wait :: any)(event.proxy))
            strike()
        end)
        victim = scope.spawn(function()
            note(id, "victim awoke", (scope.wait :: any)(event.proxy, cleanup(entry, depth, id, event)))
            note(id, "victim waited", scope.wait(duration()))
        end)
        table.insert(entry.handles, victim)
        if rand(3) == 0 then
            strike()
        else
            notify(event)
            notify(event)
        end
    end

    -- Spawn, wait for an event, cancel, notify: what makes the scheduler
    -- call the host's `arm`, `disarm` and `pass`.
    local eventful = {9, 29, 21, 32, 40, 40}
    local function step(entry: Entry, depth: number, id: number)
        local scope = entry.scope
        local choice = rand(40)
        if unruly and withEvents and not standard and rand(3) > 0 then
            choice = eventful[rand(#eventful) + 1]
        end
        if choice < 9 then
            local seconds: any = duration()
            if seconds == 0 and rand(3) == 0 then
                seconds = if rand(2) == 0 then nil else false
            end
            note(id, "waits", seconds)
            note(id, "waited", elapsed(scope.wait(seconds)))
        elseif choice < 13 and budget > 0 then
            note(id, "spawns")
            local how = rand(4)
            if how == 0 then
                -- The caller drops the handle.
                scope.spawn(body(entry, depth + 1))
            elseif how == 1 then
                note(id, "results", select("#", scope.spawn(body(entry, depth + 1))))
            else
                table.insert(entry.handles, (scope.spawn(body(entry, depth + 1))))
            end
            note(id, "spawned")
        elseif choice < 16 and budget > 0 then
            if rand(3) == 0 then
                scope.defer(body(entry, depth + 1))
            else
                table.insert(entry.handles, (scope.defer(body(entry, depth + 1))))
            end
            note(id, "deferred")
        elseif choice < 20 and budget > 0 then
            local seconds = duration()
            table.insert(entry.handles, (scope.delay(seconds, body(entry, depth + 1))))
            note(id, "delayed", seconds)
        elseif choice < 24 and #entry.handles > 0 then
            -- Now and then a task of another scope.
            local from = if rand(5) == 0 then scopes[rand(#scopes) + 1] else entry
            if #from.handles > 0 then
                local index = rand(#from.handles) + 1
                note(id, "cancels", index)
                if rand(2) == 0 then
                    note(id, "cancelled", from.handles[index].cancel())
                else
                    local ok, result = pcall(from.handles[index].cancel)
                    note(id, "tried to cancel", ok, if ok then result else brief(result))
                end
            end
        elseif choice == 24 and not standard then
            time += durations[rand(#durations) + 1]
            note(id, "works until", time)
        elseif choice == 25 then
            if rand(3) == 0 then
                note(id, "raises a value")
                error(problem, 0)
            end
            note(id, "raises")
            error("task " .. id .. " failed")
        elseif choice == 26 and rand(3) == 0 then
            note(id, "cancels scope", scope.cancel())
        elseif choice == 27 and budget > 0 then
            local ok, failure = pcall(scope.spawn, function()
                note(id, "child runs")
                if rand(2) == 0 then
                    scope.wait(duration())
                end
                if rand(2) == 0 then
                    error(problem, 0)
                end
                error("child of " .. id .. " failed")
            end)
            note(id, "child", ok, if failure == problem then "the value" else brief(failure))
        elseif choice == 28 and depth < 2 and budget > 0 then
            note(id, "opens a scope")
            local inner: Entry = {handles = {}, scope = nil}
            local ok, status = pcall(task.scope, ctx, function(innerScope)
                inner.scope = innerScope
                table.insert(scopes, inner)
                note(id, "inner current", task.current_scope() == innerScope)
                local ok, failure = pcall(scope.wait)
                note(id, "outer wait inside", ok, brief(failure))
                body(inner, depth + 1)()
            end)
            table.remove(scopes, table.find(scopes, inner) :: number)
            note(id, "scope closed", ok, if status == problem then "the value" else brief(status))
            note(id, "current again", task.current_scope() == scope)
            for index, handle in inner.handles do
                note(id, "late cancel", index, handle.cancel())
            end
        elseif choice < 32 and not standard then
            local event = events[rand(#events) + 1]
            local abandon = if rand(3) == 0 then cleanup(entry, depth, id, event) else nil
            note(id, "awaits", event.id)
            note(id, "awoke", (scope.wait :: any)(event.proxy, abandon))
        elseif choice < 34 and not standard then
            local event = events[rand(#events) + 1]
            note(id, "notifies", event.id)
            notify(event)
        elseif choice == 34 then
            local bad: {any} = {-1, 0 / 0, math.huge, "soon", true, {}}
            local value = bad[rand(#bad) + 1]
            local ok, failure = pcall(scope.wait, value)
            note(id, "bad wait", ok, brief(failure))
            ok, failure = pcall(scope.delay, value, function() end)
            note(id, "bad delay", ok, brief(failure))
            ok, failure = pcall(scope.spawn, if rand(2) == 0 then nil else 5)
            note(id, "bad spawn", ok, brief(failure))
            if rand(4) == 0 then
                -- The scheduler refuses the cleanup after the task yielded,
                -- so the error is the scope's and not this task's.
                note(id, "bad cleanup")
                ok, failure = pcall((scope.wait :: any), events[1].proxy, 5)
                note(id, "bad cleanup returned", ok, brief(failure))
            end
        elseif choice == 35 and rand(4) == 0 then
            note(id, "yields outside the scheduler")
            coroutine.yield(1, 2)
            note(id, "came back")
        elseif choice == 36 then
            note(id, "current", task.current_scope() == scope)
            local inside = coroutine.wrap(function()
                local ok, failure = pcall(scope.wait)
                return task.current_scope() == nil, ok, brief(failure)
            end)
            note(id, "from a coroutine", inside())
            local ok, owner = pcall(scope.resource_owner)
            note(id, "owner", ok, if ok then type(owner) else brief(owner))
        elseif choice == 37 and budget > 0 then
            -- A task that cancels work queued behind it, itself included.
            local handle
            handle = scope.spawn(function()
                note(id, "self cancel", handle == nil or handle.cancel())
                scope.wait(duration())
                note(id, "after self cancel", handle.cancel())
            end)
            table.insert(entry.handles, handle)
            note(id, "cancel after wait", handle.cancel(), handle.cancel())
        elseif choice == 38 then
            -- A script can reach a task's coroutine and run or close it.
            local index = rand(nextId) + 1
            local thread = threads[index]
            if thread then
                note(id, "finds", index, coroutine.status(thread))
                if rand(3) == 0 then
                    local ok, failure = pcall(coroutine.close, thread)
                    note(id, "closes it", ok, if ok then "" else brief(failure))
                else
                    local ok, failure = coroutine.resume(thread, 11)
                    note(id, "resumes it", ok, if ok then "" else brief(failure))
                end
                note(id, "leaves", index, coroutine.status(thread))
            end
        elseif choice == 40 and budget > 1 then
            rivals(entry, depth, id)
        elseif choice == 39 and not standard and rand(4) == 0 then
            note(id, "replaces the clock")
            clock.now = laterNow
        end
    end

    function body(entry: Entry, depth: number): () -> ()
        budget -= 1
        nextId += 1
        local id = nextId
        return function(...)
            threads[id] = coroutine.running()
            note(id, "starts", select("#", ...), ...)
            for _ = 1, rand(6) do
                step(entry, depth, id)
            end
            note(id, "ends")
        end
    end

    for round = 1, 2 do
        local entry: Entry = {handles = {}, scope = nil}
        clock.now = now
        local runner = coroutine.create(function()
            return pcall(task.scope, ctx, function(scope)
                entry.scope = scope
                table.insert(scopes, entry)
                note("round", round, "current", task.current_scope() == scope)
                body(entry, 0)()
            end)
        end)
        local ran, ok, status = coroutine.resume(runner)
        while ran and coroutine.status(runner) == "suspended" do
            note("script yielded", ok, task.current_scope() == nil)
            local entrance = if #scopes > 0 and budget > 0 then rand(4) else 3
            if entrance == 0 then
                -- The scope goes on, and may end, while one of its own tasks
                -- runs outside its driver.
                budget -= 1
                local owner = scopes[rand(#scopes) + 1]
                local kept = {"kept"}
                local spawned, handle = pcall(owner.scope.spawn, function()
                    note("meddler starts")
                    ran, ok, status = coroutine.resume(runner)
                    note("meddler goes on", kept[1], ran, task.current_scope() == owner.scope)
                    local ending = rand(4)
                    if ending == 0 then
                        error("the meddler failed")
                    elseif ending == 1 then
                        note("meddler waited", elapsed(owner.scope.wait(duration())))
                    elseif ending == 2 then
                        note("meddler yields")
                        coroutine.yield("meddler")
                    end
                    note("meddler ends")
                end)
                note("meddler", spawned, if spawned then type(handle) else brief(handle))
                if spawned then
                    note("meddler's handle", pcall(handle.cancel))
                end
            elseif entrance == 1 then
                local owner = scopes[rand(#scopes) + 1]
                if #owner.handles > 0 then
                    local index = rand(#owner.handles) + 1
                    note("script cancels", index)
                    -- The host may suspend this one for good.
                    local canceller = coroutine.create(function()
                        return owner.handles[index].cancel()
                    end)
                    local fine, result = coroutine.resume(canceller)
                    note("script cancelled", fine, coroutine.status(canceller), if fine then result else brief(result))
                    ran, ok, status = coroutine.resume(runner)
                    if fine and coroutine.status(canceller) == "suspended" then
                        fine, result = coroutine.resume(canceller, "on")
                        note("canceller resumed", fine, if fine then result else brief(result))
                    end
                else
                    ran, ok, status = coroutine.resume(runner)
                end
            else
                ran, ok, status = coroutine.resume(runner)
            end
        end
        note("script ran", ran)
        table.clear(scopes)
        note("round", round, ok, if status == problem then "the value" else brief(status))
        note("current after", task.current_scope() == nil)
        for index, handle in entry.handles do
            note("late cancel", index, handle.cancel())
        end
        local closed, failure = pcall(entry.scope.spawn, function() end)
        note("late spawn", closed, brief(failure))
        note("late scope cancel", entry.scope.cancel())
        for id = 1, nextId do
            local thread = threads[id]
            note("thread", id, if thread then coroutine.status(thread) else "never ran")
        end
        budget = 20
    end
    return table.concat(log, "\n")
end

return run
