--!strict
return function(root: string, links: boolean, rmdir: (string, boolean?) -> ())
    local function attempt(path: string, recursive: boolean?): string
        local ok = pcall(rmdir, root .. "/" .. path, recursive)
        return if ok then "ok" else "error"
    end

    local results = {
        attempt("empty"),
        attempt("nonempty"),
        attempt("tree/", true),
        attempt("missing", false),
        attempt("missing", true),
        attempt("file"),
        attempt("file", true),
    }
    if links then
        table.insert(results, attempt("links", true))
        table.insert(results, attempt("plain-link", true))
        table.insert(results, attempt("trailing-link/", true))
        table.insert(results, attempt("dangling", true))
    end
    return table.concat(results, " ")
end
