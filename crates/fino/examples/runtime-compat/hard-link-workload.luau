--!strict
return function(root: string, link: (string, string) -> (), symlinks: boolean)
    local function attempt(source: string, destination: string): string
        local ok = pcall(link, root .. "/" .. source, root .. "/" .. destination)
        return if ok then "ok" else "error"
    end

    local results = {
        attempt("source", "linked"),
        attempt("source", "occupied"),
        attempt("missing", "from-missing"),
        attempt("folder", "from-directory"),
        attempt("source", "missing-parent/fresh"),
        attempt("source", "linked"),
        attempt("source/", "trailing-source"),
        attempt("source", "trailing-destination/"),
    }
    if symlinks then
        table.insert(results, attempt("source", "blocked-link"))
        table.insert(results, attempt("source-symlink", "from-symlink"))
        table.insert(results, attempt("source-dangling", "from-dangling"))
    end
    return table.concat(results, " ")
end
