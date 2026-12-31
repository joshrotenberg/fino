--!strict
local base64 = require("@fino/base64")
local test = require("@fino/test")
local status = require("./status")

local ST = "\27\\"
local function osc(body: string): string
    return "\27]7501;" .. body .. ST
end
local function read(...: string): {status.Event}
    local decode = status.decoder()
    local events: {status.Event} = {}
    for _, chunk in {...} do
        for _, event in decode(chunk) do
            table.insert(events, event)
        end
    end
    return events
end
local function report(body: string): status.Report?
    local event = read(osc(body))[1]
    return if event and event.type == "report" then event else nil
end

return {
    ["reads the same events wherever the stream is split"] = function()
        local stream = "text\27[31m" .. "\27]0;title\7" .. osc("?") .. "\27[c"
            .. osc("state=blocked:kind=question:app=codex:msg=" .. base64.encode("Prüfung läuft?"))
            .. "\27]7501;state=done\7" .. "\27[0c tail"
        local expected: {status.Event} = {
            {type = "status_query"},
            {type = "attributes_query"},
            {type = "report", state = "blocked", id = "", kind = "question", app = "codex", msg = "Prüfung läuft?"},
            {type = "report", state = "done", id = ""},
            {type = "attributes_query"},
        }
        test.equal(read(stream), expected)
        test.equal(read(table.unpack(stream:split(""))), expected)
        for cut = 1, #stream - 1 do
            test.equal(read(stream:sub(1, cut), stream:sub(cut + 1)), expected)
        end
    end,
    ["reads every field"] = function()
        test.equal(report("state=working:id=build/linux:progress=40:title=TGludXg:msg=TGludXg=:app=a:app=b:new=1"),
            {type = "report", state = "working", id = "build/linux", progress = 40, title = "Linux", msg = "Linux", app = "b"} :: status.Report)
        test.equal(report(" state = idle :broken: = "), {type = "report", state = "idle", id = ""} :: status.Report)
    end,
    ["drops values that do not belong to the state"] = function()
        test.equal(report("state=done:kind=permission:progress=40"), {type = "report", state = "done", id = ""} :: status.Report)
        test.equal(report("state=blocked:kind=other:progress=101"), {type = "report", state = "blocked", id = ""} :: status.Report)
    end,
    ["ignores a report that breaks the protocol"] = function()
        for _, body in {
            "", "state=ready", "msg=TGludXg=", "state=done:id=", "state=done:id=a//b", "state=done:id=" .. string.rep("a", 33),
            "state=done:id=1/2/3/4/5/6/7/8/9", "state=done:id=a b", "state=done:msg=A", "state=done:msg=" .. base64.encode("two\nlines"),
            "state=done:title=" .. base64.encode("\194\155"), "state=done:msg=" .. base64.encode("\255"),
            "state=done:title=" .. base64.encode(string.rep("t", 193)), "state=done:msg=TGludXg" .. string.rep("=", 2800),
        } do
            test.equal(read(osc(body)), {})
        end
    end,
    ["accepts the longest text and sequence, and nothing longer"] = function()
        local longest = string.rep("m", 2048)
        local kept = report("state=done:msg=" .. base64.encode(longest))
        test.equal(kept and kept.msg, longest)
        test.equal(report("state=done:msg=" .. base64.encode(longest .. "m")), nil)
        for _, ending in {ST, "\7"} do
            local head = "\27]7501;state=done:x="
            local fill = 4096 - #head - #ending
            local exact = head .. string.rep("x", fill)
            test.equal(#read(exact .. ending), 1)
            test.equal(#read(exact, ending), 1)
            test.equal(#read(exact .. "x" .. ending), 0)
            test.equal(#read(exact .. "x", ending), 0)
        end
    end,
    ["drops an oversized sequence and reads the next one"] = function()
        local long = string.rep("x", 1000)
        local done: {status.Event} = {{type = "report", state = "done", id = ""}}
        test.equal(read("\27]7501;state=idle:x=", long, long, long, long, long, ST .. osc("state=done")), done)
        test.equal(read(osc("state=idle:x=" .. string.rep("x", 5000)) .. osc("state=done")), done)
        test.equal(read("\27]7501;state=idle:x=", long, long, long, long, long, "\27", "\\", osc("state=done")), done)
    end,
    ["drops a sequence that another escape or a cancel cuts off"] = function()
        local done: {status.Event} = {{type = "report", state = "done", id = ""}}
        test.equal(read("\27]7501;state=idle\27[31m" .. osc("state=done")), done)
        test.equal(read("\27]7501;state=idle" .. osc("state=done")), done)
        test.equal(read("\27]7501;state=idle\24" .. osc("state=done")), done)
    end,
}
