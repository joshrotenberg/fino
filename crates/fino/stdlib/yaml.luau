--!strict
export type Null = {read kind: "null"}
export type Mapping = {[string]: Value?}
export type Value = boolean | number | string | Null | {Value} | Mapping

type Module = {
    read decode: (string) -> Value,
    read null: Null,
}

return {} :: Module
