--!strict
type Module = {
    read sha256: (bytes: string) -> string,
}

return {} :: Module
