--!strict
export type Hasher = {
    read update: (bytes: string) -> (),
    read finish: () -> string,
}
-- Any `fs`: naming sha256_file here would refuse a context type that a script or
-- host wrote without it. The function raises when the host does not provide it.
export type FileContext = {read fs: {}}
type Module = {
    read sha256: (bytes: string) -> string,
    read sha256_file: (ctx: FileContext, path: string) -> string,
    read sha256_hasher: () -> Hasher,
}

return {} :: Module
