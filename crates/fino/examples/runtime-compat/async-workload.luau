--!strict
local workload = {}

type Callback = () -> ()
type Reply = {status: number?, body: string?, headers: {[string]: string}?}
type Response = {status: number, ok: boolean, body: string, headers: {[string]: string}}

function workload.scheduler(
    spawn: (Callback) -> thread,
    defer: (Callback) -> thread,
    delay: (number, Callback | thread) -> thread,
    wait: (number) -> number,
    cancel: (thread) -> ()
)
    local spawned, deferred, delayed, cancelled = false, false, false, false
    spawn(function()
        spawned = true
    end)
    local spawnIsImmediate = spawned
    defer(function()
        deferred = true
    end)
    assert(not deferred, "deferred callback ran before the caller yielded")
    delay(0.01, function()
        delayed = true
    end)
    local scheduled = coroutine.create(function()
        cancelled = true
    end)
    delay(0.02, scheduled)
    cancel(scheduled)
    local elapsed = wait(0.12)
    assert(elapsed > 0 and spawned and deferred and delayed and not cancelled,
        "expected spawn, defer, delay, wait, and cancellation")
    print("scheduler: " .. (if spawnIsImmediate then "immediate" else "queued")
        .. " spawn, deferred callback, timer, cancellation")
end

function workload.reply(method: string, route: string, body: string, headers: {[string]: string}): Reply
    if method == "POST" and route == "/echo" and headers["x-fixture"] == "compat" then
        return {status = 202, body = body, headers = {["x-fixture-reply"] = "echo"}}
    end
    return {status = 404, body = "missing"}
end

function workload.http(
    port: number,
    request: (string, "GET" | "POST", string?, {[string]: string}?) -> Response
)
    assert(port > 0, "server should report its assigned port")
    local url = "http://127.0.0.1:" .. tostring(port)
    local payload = "echo\0bytes\n"
    local success = request(url .. "/echo", "POST", payload, {["x-fixture"] = "compat"})
    assert(success.ok and success.status == 202 and success.body == payload,
        string.format("unexpected echo: %d, %q", success.status, success.body))
    assert(success.headers["x-fixture-reply"] == "echo", "reply header missing")
    local missing = request(url .. "/missing", "GET", nil, nil)
    assert(not missing.ok and missing.status == 404 and missing.body == "missing")
end

return workload
