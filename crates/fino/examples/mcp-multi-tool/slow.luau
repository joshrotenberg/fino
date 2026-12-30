--!strict
local calls = 0

local function spin()
    while true do
    end
end

return {
    tool = {
        name = "slow",
        description = "Count calls and optionally run until cancelled.",
        timeout_ms = 2500,
        input = {type = "object", properties = {busy = {type = "boolean"}}, additionalProperties = false},
        output = {type = "object", properties = {calls = {type = "integer"}}, required = {"calls"}},
    },
    run = function(args: {busy: boolean?}): {calls: number}
        calls += 1
        if args.busy then
            print("slow tool started")
            -- Catch the first interrupt to exercise repeated delivery.
            pcall(spin)
            spin()
        end
        return {calls = calls}
    end,
}
