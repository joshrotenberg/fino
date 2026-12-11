--!strict
type Match = {read start: number, read finish: number, read text: string}
type Find = (pattern: string, text: string) -> Match?

return function(find: Find): string
    local text = "é: β42, β73"
    local first = assert(find([[\p{Greek}[0-9]+]], text))
    assert(first.start == 5 and first.finish == 8 and first.text == "β42")
    assert(string.sub(text, first.start, first.finish) == first.text)
    assert(find("[0-9]+", "é") == nil)
    local empty = assert(find("$", "é"))
    assert(empty.text == "" and empty.start == 3 and empty.finish == 2)
    assert(string.sub("é", empty.start, empty.finish) == "")
    local ok, err = pcall(find, "[", text)
    assert(not ok and string.find(tostring(err), "unclosed character class", 1, true))
    return "first Unicode match, byte offsets, empty match, miss and invalid pattern"
end
