--!strict
export type Groups = {read [number | string]: string?}
export type Match = {read start: number, read finish: number, read text: string, read groups: Groups}

type Module = {
    read find: (pattern: string, text: string) -> Match?,
    read find_all: (pattern: string, text: string) -> {Match},
    read replace_all: (pattern: string, text: string, replacement: string | ((match: Match) -> string)) -> string,
}

return {} :: Module
