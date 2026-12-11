--!strict
return function(parse: (string) -> number, format: (number) -> string, utc: string, negative: string): string
    assert(parse("1969-12-31T19:00:00.125-05:00") == 125)
    assert(parse("1969-12-31T23:59:59.999Z") == -1)
    assert(parse("2024-02-29T00:00:00+05:30") == 1709145000000)
    assert(format(-1) == negative)
    assert(format(1709145000000) == "2024-02-28T18:30:00" .. utc)
    assert(format(125) == "1970-01-01T00:00:00.125" .. utc)
    assert(parse(format(125)) == 125)
    assert(not pcall(parse, "2025-02-29T00:00:00Z"))
    return "offsets, leap day, Unix milliseconds and UTC formatting"
end
