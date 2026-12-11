--!strict
type Module = {
    read compress: (bytes: string) -> string,
    read decompress: (gzip: string) -> string,
}

return {} :: Module
