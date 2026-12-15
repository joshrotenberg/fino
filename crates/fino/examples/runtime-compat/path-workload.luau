--!strict
export type Row = {string | boolean}

return function(
    normalize: (string) -> string,
    basename: (string) -> string?,
    dirname: (string) -> string,
    join: (string, string) -> (string | false, string | false)
): {Row}
    local rows: {Row} = {}
    for _, input in {
        "", ".", "..", "report.csv", "/", "/../../x", "a//b/", "a/./b//../c",
        "a/../..", "a/.", "café/🧪.txt", "../a/../../b", "missing/../path-compat.txt",
    } do
        table.insert(rows, {input, normalize(input), basename(input) or false, dirname(input)})
    end
    for _, pair in {
        {"root/dir", "child.txt"},
        {"/root/dir", "../child.txt"},
        {"root/dir", "/foreign.txt"},
        {"/root/dir", "/foreign.txt"},
        {"root/dir", ""},
        {"", "café/🧪.txt"},
        {"a//b", "./child"},
    } do
        local base, child = pair[1], pair[2]
        local raw, normalized = join(base, child)
        table.insert(rows, {"join", base, child, raw, normalized})
    end
    return rows
end
