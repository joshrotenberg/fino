--!strict
local workload = {}

type Reply = {status: number?, body: string?, headers: {[string]: string}?}
type Response = {status: number, ok: boolean, body: string, headers: {[string]: string}}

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

function workload.responseUrl(port: string): string
    return "http://127.0.0.1:" .. tostring(assert(tonumber(port))) .. "/response"
end

function workload.response(status: number, body: string, parts: string | {string})
    assert(status == 202, "expected HTTP 202")
    assert(body == "http\0\255\n", "unexpected HTTP response bytes")
    if type(parts) == "string" then
        print("x-part=" .. parts)
    else
        for index, value in ipairs(parts) do
            print(string.format("x-part[%d]=%s", index, value))
        end
    end
end

return workload
