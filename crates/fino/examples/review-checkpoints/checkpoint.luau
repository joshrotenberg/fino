--!strict
local json = require("@fino/json")
local fs = require("@fino/fs")
local fsTypes = require("@fino/fs-types")

export type Context = fsTypes.Context & fsTypes.MetadataContext & fsTypes.WriteContext

type Object = {[string]: unknown}
export type Provider = "claude" | "codex"
type Severity = "critical" | "high" | "medium" | "low"
export type Finding = {severity: Severity, title: string, detail: string, evidence: string}
export type Report = {
    version: number,
    session_id: string,
    turn: number,
    ended_at: string?,
    reviewer: Provider,
    reviewer_session_id: string,
    findings: {Finding},
}

local function object(value: unknown, label: string): Object
    assert(type(value) == "table" and value ~= json.null and not json.is_array(value), "expected " .. label)
    return value :: Object
end

local function stringField(value: unknown, label: string, maxBytes: number): string
    assert(type(value) == "string" and #value > 0 and #value <= maxBytes, "invalid " .. label)
    return value
end

local MAX_SAFE_TURN = 9007199254740991

local function turnNumber(value: unknown): number
    assert(type(value) == "number" and value >= 1 and value <= MAX_SAFE_TURN and value % 1 == 0, "invalid turn number")
    return value
end

local function timeField(value: unknown): string?
    if value == nil or value == json.null then return nil end
    return stringField(value, "turn end timestamp", 64)
end

local function finding(raw: unknown): Finding
    local row = object(raw, "a finding object")
    local severity = row.severity
    assert(severity == "critical" or severity == "high" or severity == "medium" or severity == "low", "invalid finding severity")
    return {
        severity = severity,
        title = stringField(row.title, "finding title", 256),
        detail = stringField(row.detail, "finding detail", 4096),
        evidence = stringField(row.evidence, "finding evidence", 512),
    }
end

local function findings(value: unknown): {Finding}
    assert(type(value) == "table" and json.is_array(value), "expected a findings array")
    local rows = value :: {unknown}
    assert(#rows <= 16, "too many findings")
    local result = json.array({} :: {Finding})
    for _, raw in rows do
        table.insert(result, finding(raw))
    end
    return result
end

local function decodeReport(value: unknown): Report
    local row = object(value, "a review checkpoint")
    assert(row.version == 1, "unsupported review checkpoint version")
    local reviewer = row.reviewer
    assert(reviewer == "claude" or reviewer == "codex", "invalid checkpoint reviewer")
    local session = stringField(row.session_id, "session ID", 128)
    local reviewerSession = stringField(row.reviewer_session_id, "reviewer session ID", 128)
    assert(reviewerSession ~= session, "checkpoint reviewer must be independent")
    return {
        version = 1, session_id = session, turn = turnNumber(row.turn), ended_at = timeField(row.ended_at),
        reviewer = reviewer, reviewer_session_id = reviewerSession, findings = findings(row.findings),
    }
end

local function read(ctx: fsTypes.Context & fsTypes.MetadataContext, path: string): (Report?, string?)
    local info = fs.metadata(ctx, path)
    if info == nil then return nil, nil end
    assert(info.kind == "file" and info.size ~= nil and info.size <= 131072, "invalid review checkpoint file")
    local contents = ctx.fs.read(path)
    assert(#contents <= 131072, "invalid review checkpoint file")
    return decodeReport(json.decode(contents)), contents
end

return {read = read, object = object, string_field = stringField, turn_number = turnNumber,
    time_field = timeField, finding = finding, findings = findings}
