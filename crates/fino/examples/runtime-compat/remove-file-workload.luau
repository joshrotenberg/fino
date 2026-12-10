--!strict
return function(root: string, links: boolean, removeFile: (string) -> ())
    local function attempt(path: string): string
        local ok = pcall(removeFile, root .. "/" .. path)
        return if ok then "ok" else "error"
    end

    local results = {attempt("regular"), attempt("missing"), attempt("directory")}
    if links then
        table.insert(results, attempt("file-link"))
        table.insert(results, attempt("dir-link"))
        table.insert(results, attempt("dangling"))
        table.insert(results, attempt("file-link-slash/"))
        table.insert(results, attempt("dir-link-slash/"))
    end
    return table.concat(results, " ")
end
