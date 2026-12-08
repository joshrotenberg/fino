--!strict
export type Context = {read fs: {read: (string) -> string}}
export type Lines = {string}
export type Entry = {name: string, kind: "file" | "directory" | "symlink" | "other"}
export type Entries = {Entry}
export type ListingContext = {read fs: {list: (string) -> Entries}}
export type Paths = {string}
export type GlobContext = {read fs: {glob: (string, string) -> Paths}}
return {}
