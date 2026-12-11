--!strict
export type Match = {read start: number, read finish: number, read text: string}

type Module = {
    read find: (pattern: string, text: string) -> Match?,
}

return {} :: Module
