--!strict
local json = require("@fino/json")
local io = require("@fino/io-types")
local mcp = require("@fino/mcp")
local session_list = require("./session-list")

export type Context = mcp.Context & io.OutputContext
export type Session = {session_id: string, state: string, provider: string?}
export type Summary = {outcome: string, sessions: {Session}}

local function summarize(reply: session_list.Output): Summary
    local outcome = reply.outcome
    local rows = reply.sessions
    assert(type(outcome) == "string" and type(rows) == "table", "invalid Due session-list response")
    local sessions = json.array({} :: {Session})
    for index, value in rows :: {unknown} do
        assert(index == #sessions + 1 and type(value) == "table", "invalid Due session row")
        local row = value :: {[string]: unknown}
        local id, state, provider = row.session_id, row.state, row.provider
        assert(type(id) == "string" and type(state) == "string", "invalid Due session ID or state")
        assert(provider == nil or provider == json.null or type(provider) == "string", "invalid Due session provider")
        table.insert(sessions, {
            session_id = id,
            state = state,
            provider = if type(provider) == "string" then provider else nil,
        })
    end
    return {outcome = outcome, sessions = sessions}
end

return {summarize = summarize}
