--!strict
export type Row = {string | boolean}

return function(
    normalize: (string) -> string,
    basename: (string) -> string?,
    dirname: (string) -> string
): {Row}
    local rows: {Row} = {}
    for _, input in {
        "", ".", "..", "report.csv", "/", "/../../x", "a//b/", "a/./b//../c",
        "a/../..", "a/.", "café/🧪.txt", "../a/../../b", "missing/../path-compat.txt",
    } do
        table.insert(rows, {input, normalize(input), basename(input) or false, dirname(input)})
    end
    return rows
end
