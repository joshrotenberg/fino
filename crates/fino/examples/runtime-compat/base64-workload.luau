--!strict
type Codec = (string) -> string
return function(encode: Codec, decode: Codec): string
    for _, vector in {
        {"", ""}, {"f", "Zg=="}, {"fo", "Zm8="}, {"foo", "Zm9v"},
        {"foob", "Zm9vYg=="}, {"fooba", "Zm9vYmE="}, {"foobar", "Zm9vYmFy"},
        {string.char(0, 255, 254, 251), "AP/++w=="},
    } do
        assert(encode(vector[1]) == vector[2] and decode(vector[2]) == vector[1])
    end
    for _, invalid in {"A", "Zg=!", "Z g==", "Zh==", "Zm9=", "-_8="} do
        assert(not pcall(decode, invalid), invalid)
    end
    return "RFC vectors, binary bytes, invalid alphabet and pad bits"
end
