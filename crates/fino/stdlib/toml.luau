--!strict
export type Value = boolean | number | string | {Value} | Document
export type Document = {[string]: Value?}

local function decode(_text: string): Document
    error("native TOML module")
end

return {decode = decode} :: {read decode: (string) -> Document}
