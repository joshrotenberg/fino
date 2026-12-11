--!strict
type Module = {
    read encode: (bytes: string) -> string,
    read decode: (text: string) -> string,
}

return {} :: Module
