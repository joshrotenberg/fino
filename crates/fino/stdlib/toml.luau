--!strict
export type Value = boolean | number | string | {Value} | Document
export type Document = {[string]: Value?}

export type DateTime = {read text: string}
export type InputValue = boolean | number | string | DateTime | {read [number]: InputValue} | Input
export type Input = {read [string]: InputValue?}

type Module = {
    read decode: (string) -> Document,
    read encode: (Input) -> string,
    read array: <T>({T}?) -> {T},
    read datetime: (string) -> DateTime,
}

return {} :: Module
