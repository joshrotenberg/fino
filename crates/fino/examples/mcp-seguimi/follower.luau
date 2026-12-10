--!strict
local fs = require("@fino/fs")
local json = require("@fino/json")
local checkpoint = require("./checkpoint")

export type Context = checkpoint.Context
export type Item = {id: number, turn: number, finding: checkpoint.Finding}
export type State = {
    version: number,
    workspace: string,
    session_id: string,
    reviewer: checkpoint.Provider,
    reviewer_session_id: string,
    through_turn: number,
    ended_at: string?,
    acknowledged: number,
    pending: {Item},
}

local MAX_BYTES = 524288
local MAX_PENDING = 64
local MAX_CURSOR = 9007199254740991

local function cursor(value: unknown): number
    assert(type(value) == "number" and value >= 0 and value <= MAX_CURSOR and value % 1 == 0, "invalid delivery cursor")
    return value
end

local function decode(value: unknown): State
    local row = checkpoint.object(value, "a follower checkpoint")
    assert(row.version == 1, "unsupported follower checkpoint version")
    local reviewer = row.reviewer
    assert(reviewer == "claude" or reviewer == "codex", "invalid follower reviewer")
    local session = checkpoint.string_field(row.session_id, "session ID", 128)
    local reviewerSession = checkpoint.string_field(row.reviewer_session_id, "reviewer session ID", 128)
    assert(session ~= reviewerSession, "follower reviewer must be independent")
    local acknowledged = cursor(row.acknowledged)
    local through = checkpoint.turn_number(row.through_turn)
    local raw = row.pending
    assert(type(raw) == "table" and json.is_array(raw), "expected a pending findings array")
    local entries = raw :: {unknown}
    assert(#entries <= MAX_PENDING and #entries <= MAX_CURSOR - acknowledged, "invalid pending findings count")
    local pending = json.array({} :: {Item})
    local lastTurn = 0
    for index, entry in entries do
        local item = checkpoint.object(entry, "a pending finding")
        local id, turn = cursor(item.id), checkpoint.turn_number(item.turn)
        assert(id == acknowledged + index and turn >= lastTurn and turn <= through, "invalid pending finding order")
        table.insert(pending, {id = id, turn = turn, finding = checkpoint.finding(item.finding)})
        lastTurn = turn
    end
    return {
        version = 1, workspace = checkpoint.string_field(row.workspace, "workspace", 4096),
        session_id = session, reviewer = reviewer, reviewer_session_id = reviewerSession,
        through_turn = through, ended_at = checkpoint.time_field(row.ended_at),
        acknowledged = acknowledged, pending = pending,
    }
end

local function read(ctx: Context, path: string): (State?, string?)
    local info = fs.metadata(ctx, path)
    if info == nil then return nil, nil end
    assert(info.kind == "file" and info.size ~= nil and info.size <= MAX_BYTES, "invalid follower checkpoint file")
    local bytes = ctx.fs.read(path)
    assert(#bytes <= MAX_BYTES, "invalid follower checkpoint file")
    return decode(json.decode(bytes)), bytes
end

local function save(ctx: Context, path: string, original: string?, state: State)
    local bytes = json.encode(state) .. "\n"
    assert(#bytes <= MAX_BYTES, "follower checkpoint size limit exceeded")
    local _, current = read(ctx, path)
    assert(current == original, "follower checkpoint changed during the operation")
    fs.write(ctx, path, bytes)
end

local function advance(workspace: string, previous: State?, report: checkpoint.Report): State
    local acknowledged = if previous then previous.acknowledged else 0
    local pending = json.array(if previous then table.clone(previous.pending) else {} :: {Item})
    local total = #pending + #report.findings
    assert(total <= MAX_PENDING and total <= MAX_CURSOR - acknowledged, "pending findings limit exceeded")
    for _, finding in report.findings do
        table.insert(pending, {id = acknowledged + #pending + 1, turn = report.turn, finding = finding})
    end
    return {
        version = 1, workspace = workspace, session_id = report.session_id, reviewer = report.reviewer,
        reviewer_session_id = report.reviewer_session_id, through_turn = report.turn, ended_at = report.ended_at,
        acknowledged = acknowledged, pending = pending,
    }
end

local function acknowledge(state: State, value: unknown): boolean
    local id = cursor(value)
    assert(id <= state.acknowledged + #state.pending, "delivery cursor exceeds pending findings")
    if id <= state.acknowledged then return false end
    local remaining = json.array({} :: {Item})
    for index = id - state.acknowledged + 1, #state.pending do
        table.insert(remaining, state.pending[index])
    end
    state.acknowledged = id
    state.pending = remaining
    return true
end

return {read = read, save = save, advance = advance, acknowledge = acknowledge}
