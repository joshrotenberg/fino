--!strict
export type Value = boolean | number | string | {Value} | Document
export type Document = {[string]: Value?}

export type DateTime = {read text: string}

type Module = {
    read decode: (string) -> Document,
    read encode: ({}) -> string,
    read array: <T>({T}?) -> {T},
    read datetime: (string) -> DateTime,
}

return {} :: Module
