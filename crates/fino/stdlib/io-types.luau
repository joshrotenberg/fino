--!strict
export type ByteInputContext = {read io: {
    read read: ((maxBytes: number) -> string?)?,
    -- Returns the rest of the input, or `maxBytes + 1` bytes of more input.
    read read_all: ((maxBytes: number) -> string)?,
}}
export type InputContext = {read io: {read_line: () -> string?}}
export type OutputContext = {read io: {write_line: (string) -> ()}}
export type WriteContext = {read io: {write: (string) -> ()}}
export type ErrorContext = {read io: {write_error_line: (string) -> ()}}
export type ErrorWriteContext = {read io: {write_error: (string) -> ()}}
return {}
