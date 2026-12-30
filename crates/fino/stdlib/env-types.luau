--!strict
export type Context = {
    read env: {
        get: (string) -> string?,
        read names: (() -> {string})?,
    },
}
return {}
