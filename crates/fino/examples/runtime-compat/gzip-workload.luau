--!strict
type Codec = (string) -> string
return function(compress: Codec, decompress: Codec, allMembers: boolean): string
    -- Python gzip.compress(string bytes 00 ff 46 69 6e 6f 0a, mtime=0).
    local external = string.char(31,139,8,0,0,0,0,0,2,255,99,248,239,150,153,151,207,5,0,142,25,204,168,7,0,0,0)
    local raw = string.char(0, 255) .. "Fino\n"
    assert(decompress(external) == raw)
    local empty = compress("")
    assert(#empty >= 18 and decompress(empty) == "")
    local member = compress(raw)
    assert(string.sub(member, 1, 3) == string.char(31, 139, 8) and decompress(member) == raw)
    local joined = external .. empty .. compress("next")
    assert(decompress(joined) == (if allMembers then raw .. "next" else raw))
    if allMembers then
        assert(not pcall(decompress, member .. "junk"))
    else
        assert(decompress(member .. "junk") == raw)
    end
    local damaged = string.sub(external, 1, -9) .. string.rep("\0", 4) .. string.sub(external, -4)
    for _, invalid in {"", "not gzip", damaged, string.sub(external, 1, -2)} do
        assert(not pcall(decompress, invalid))
    end
    assert(decompress(external) == raw)
    return "binary round trip, external member, trailers and concatenation"
end
