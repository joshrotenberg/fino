--!strict
export type Sample = {bytes: number, sha256: string}

local function fromValue(row: unknown): Sample
    assert(type(row) == "table", "expected a checksum object")
    local fields = row :: {[string]: unknown}
    local bytes, digest = fields.bytes, fields.sha256
    assert(type(bytes) == "number" and bytes >= 0 and bytes % 1 == 0, "invalid byte count")
    assert(type(digest) == "string" and #digest == 64 and string.match(digest, "^[0-9a-f]+$"), "invalid SHA-256")
    return {bytes = bytes, sha256 = digest}
end

return {fromValue = fromValue}
