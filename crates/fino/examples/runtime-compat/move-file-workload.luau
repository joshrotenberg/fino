--!strict
return function(root: string, links: boolean, moveFile: (string, string, boolean?) -> ())
    local function attempt(source: string, destination: string, overwrite: boolean?): string
        local ok = pcall(moveFile, root .. "/" .. source, root .. "/" .. destination, overwrite)
        return if ok then "ok" else "error"
    end

    local results = {
        attempt("src-fresh", "dest-fresh"),
        attempt("src-existing", "dest-existing"),
        attempt("src-overwrite", "dest-overwrite", true),
        attempt("src-self", "src-self", true),
        attempt("src-self", "src-self"),
        attempt("missing", "dest-missing", false),
    }
    if links then
        table.insert(results, attempt("src-link", "from-link"))
        table.insert(results, attempt("src-dangling", "from-dangling"))
        table.insert(results, attempt("src-dir-link", "from-dir-link"))
        table.insert(results, attempt("src-to-link", "dest-link"))
        table.insert(results, attempt("src-to-link-ow", "dest-link-ow", true))
        table.insert(results, attempt("src-to-dangling", "dest-dangling"))
        table.insert(results, attempt("src-to-dangling-ow", "dest-dangling-ow", true))
        table.insert(results, attempt("src-to-dir-link", "dest-dir-link", true))
        table.insert(results, attempt("src-relative", "relocated/from-relative"))
    end
    return table.concat(results, " ")
end
