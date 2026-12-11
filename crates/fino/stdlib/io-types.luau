--!strict
export type ByteInputContext = {read io: {read read: ((maxBytes: number) -> string?)?}}
export type InputContext = {read io: {["read-line"]: () -> string?}}
export type OutputContext = {read io: {["write-line"]: (string) -> ()}}
export type WriteContext = {read io: {write: (string) -> ()}}
export type ErrorContext = {read io: {["write-error-line"]: (string) -> ()}}
export type ErrorWriteContext = {read io: {["write-error"]: (string) -> ()}}
return {}
