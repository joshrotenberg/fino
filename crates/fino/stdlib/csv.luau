--!strict
-- Static signatures for the runner's native CSV module.
export type Row = {string}
export type Rows = {Row}

local function encode(_rows: Rows): string
    error("native CSV module")
end

local function decode(_text: string): Rows
    error("native CSV module")
end

return {encode = encode, decode = decode}
