--!strict
export type OutputContext = {read io: {["write-line"]: (string) -> ()}}
export type ErrorContext = {read io: {["write-error-line"]: (string) -> ()}}
return {}
