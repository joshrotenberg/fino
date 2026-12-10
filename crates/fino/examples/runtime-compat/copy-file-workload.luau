--!strict
return function(root: string, links: boolean, copyFile: (string, string, boolean?) -> ())
    local function attempt(source: string, destination: string, overwrite: boolean?): string
        local ok = pcall(copyFile, root .. "/" .. source, root .. "/" .. destination, overwrite)
        return if ok then "ok" else "error"
    end

    local results = {
        attempt("source", "fresh"),
        attempt("source", "default-target"),
        attempt("source", "overwrite-target", true),
        attempt("self", "self", true),
        attempt("missing", "missing-output", false),
    }
    if links then
        table.insert(results, attempt("source-link", "from-link"))
        table.insert(results, attempt("dangling-source", "from-dangling"))
        table.insert(results, attempt("source", "to-link-default"))
        table.insert(results, attempt("source", "to-link-overwrite", true))
        table.insert(results, attempt("source", "to-dangling", true))
        table.insert(results, attempt("source", "to-dir-link", true))
        table.insert(results, attempt("from-dir-link", "from-dir-copy"))
    end
    return table.concat(results, " ")
end
