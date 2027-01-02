--!strict
-- The native half of `@fino/hash`, which alone can require it.
type Hasher = {
    read update: (bytes: string) -> (),
    read finish: () -> string,
}
type Module = {
    read sha256: (bytes: string) -> string,
    read sha256_hasher: () -> Hasher,
}

return {} :: Module
