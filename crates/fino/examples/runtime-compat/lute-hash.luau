--!strict
local crypto = require("@lute/crypto")
local workload = require("./hash-workload")
print(workload(function(bytes)
    local digest = crypto.digest(crypto.hash.sha256, bytes)
    assert(buffer.len(digest) == 32)
    local hex = table.create(32) :: {string}
    for i = 0, 31 do
        hex[i + 1] = string.format("%02x", buffer.readu8(digest, i))
    end
    return table.concat(hex)
end))
