--!strict
type Module = {
    read now: () -> number,
    read parse_rfc3339: (timestamp: string) -> number,
    read format_rfc3339: (unix_millis: number) -> string,
}

return {} :: Module
