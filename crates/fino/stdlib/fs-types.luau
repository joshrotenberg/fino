--!strict
export type Context = {read fs: {read: (string) -> string}}
export type BoundedReadContext = {read fs: {read read_bounded: (path: string, maxBytes: number) -> string}}
export type WriteContext = {read fs: {read write: (path: string, contents: string) -> ()}}
export type WriteNewContext = {read fs: {read write_new: (path: string, contents: string, mode: number) -> ()}}
export type RemoveFileContext = {read fs: {read remove_file: (path: string) -> ()}}
export type SymlinkKind = "file" | "directory"
export type SymlinkContext = {
    read fs: {read symlink: (target: string, link: string, targetKind: SymlinkKind?) -> ()},
}
export type ReadLinkContext = {read fs: {read read_link: (path: string) -> string}}
export type HardLinkContext = {read fs: {read hard_link: (source: string, link: string) -> ()}}
export type CopyFileOptions = {overwrite: boolean?}
export type CopyFileContext = {
    read fs: {read copy_file: (source: string, destination: string, options: CopyFileOptions?) -> ()},
}
export type CopyDirOptions = {overwrite: boolean?}
export type CopyDirContext = {
    read fs: {read copy_dir: (source: string, destination: string, options: CopyDirOptions?) -> ()},
}
export type MoveFileOptions = {overwrite: boolean?}
export type MoveFileContext = {
    read fs: {read move_file: (source: string, destination: string, options: MoveFileOptions?) -> ()},
}
export type MkdirOptions = {parents: boolean?}
export type MkdirContext = {read fs: {read mkdir: (path: string, options: MkdirOptions?) -> ()}}
export type RmdirOptions = {recursive: boolean?}
export type RmdirContext = {read fs: {read rmdir: (path: string, options: RmdirOptions?) -> ()}}
export type Lines = {string}
export type Kind = "file" | "directory" | "symlink" | "other"
export type Entry = {name: string, kind: Kind}
export type Metadata = {
    kind: Kind,
    size: number?,
    readonly: boolean,
    links: number?,
    mode: number?,
    modified: number?,
}
export type MetadataContext = {read fs: {read metadata: (path: string) -> Metadata?}}
export type Entries = {Entry}
export type ListingContext = {read fs: {list: (string) -> Entries}}
export type Paths = {string}
export type GlobContext = {read fs: {glob: (string, string) -> Paths}}
export type WatchContext = {
    read fs: {read watch: (owner: unknown, path: string, recursive: boolean?) -> (() -> boolean)},
}
export type TempParent = string?
export type TempDirContext = {
    read fs: {read temp_dir: (owner: unknown, parent: TempParent) -> string},
}
export type TempFileContext = {
    read fs: {read temp_file: (owner: unknown, parent: TempParent) -> string},
}
return {}
