--!strict
-- Static signatures for the runner's native JSON module.
local function encode(_value: unknown): string
    error("native JSON module")
end

local function decode(_text: string): unknown
    error("native JSON module")
end

local function array<T>(_values: {T}?): {T}
    error("native JSON module")
end

local function is_array(_value: unknown): boolean
    error("native JSON module")
end

return {encode = encode, decode = decode, array = array, is_array = is_array, null = nil :: unknown}
