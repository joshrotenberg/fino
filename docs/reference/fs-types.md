<!-- Generated from crates/fino/reference/fs-types.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# fs-types

Holds the types that `@fino/fs` uses. It has no functions. Require it to name one of these types in a script or to type a filesystem that an embedding program supplies.

```luau
local fs_types = require("@fino/fs-types")
```

## Types

### type Context

```luau
type Context = {read fs: {read: (string) -> string}}
```

### type BoundedReadContext

```luau
type BoundedReadContext = {
    read fs: {read read_bounded: (path: string, maxBytes: number) -> string},
}
```

### type WriteContext

```luau
type WriteContext = {read fs: {read write: (path: string, contents: string) -> ()}}
```

### type WriteNewContext

```luau
type WriteNewContext = {
    read fs: {read write_new: (path: string, contents: string, mode: number) -> ()},
}
```

### type RemoveFileContext

```luau
type RemoveFileContext = {read fs: {read remove_file: (path: string) -> ()}}
```

### type SymlinkKind

```luau
type SymlinkKind = "file" | "directory"
```

### type SymlinkContext

```luau
type SymlinkContext = {
    read fs: {
        read symlink: (target: string, link: string, targetKind: ("file" | "directory")?) -> (),
    },
}
```

### type ReadLinkContext

```luau
type ReadLinkContext = {read fs: {read read_link: (path: string) -> string}}
```

### type HardLinkContext

```luau
type HardLinkContext = {read fs: {read hard_link: (source: string, link: string) -> ()}}
```

### type CopyFileOptions

```luau
type CopyFileOptions = {overwrite: boolean?}
```

### type CopyFileContext

```luau
type CopyFileContext = {
    read fs: {
        read copy_file: (source: string, destination: string, options: CopyFileOptions?) -> (),
    },
}
```

### type CopyDirOptions

```luau
type CopyDirOptions = {overwrite: boolean?}
```

### type CopyDirContext

```luau
type CopyDirContext = {
    read fs: {
        read copy_dir: (source: string, destination: string, options: CopyDirOptions?) -> (),
    },
}
```

### type MoveFileOptions

```luau
type MoveFileOptions = {overwrite: boolean?}
```

### type MoveFileContext

```luau
type MoveFileContext = {
    read fs: {
        read move_file: (source: string, destination: string, options: MoveFileOptions?) -> (),
    },
}
```

### type MkdirOptions

```luau
type MkdirOptions = {parents: boolean?}
```

### type MkdirContext

```luau
type MkdirContext = {read fs: {read mkdir: (path: string, options: MkdirOptions?) -> ()}}
```

### type RmdirOptions

```luau
type RmdirOptions = {recursive: boolean?}
```

### type RmdirContext

```luau
type RmdirContext = {read fs: {read rmdir: (path: string, options: RmdirOptions?) -> ()}}
```

### type Lines

```luau
type Lines = {string}
```

### type Kind

```luau
type Kind = "file" | "directory" | "symlink" | "other"
```

### type Entry

```luau
type Entry = {name: string, kind: Kind}
```

### type Metadata

```luau
type Metadata = {
    kind: Kind,
    size: number?,
    readonly: boolean,
    links: number?,
    mode: number?,
    modified: number?,
}
```

### type MetadataContext

```luau
type MetadataContext = {read fs: {read metadata: (path: string) -> Metadata?}}
```

### type Entries

```luau
type Entries = {Entry}
```

### type ListingContext

```luau
type ListingContext = {read fs: {list: (string) -> {Entry}}}
```

### type Paths

```luau
type Paths = {string}
```

### type GlobContext

```luau
type GlobContext = {read fs: {glob: (string, string) -> {string}}}
```

### type WatchContext

```luau
type WatchContext = {
    read fs: {
        read watch: (owner: unknown, path: string, recursive: boolean?) -> (() -> boolean),
    },
}
```

### type TempParent

```luau
type TempParent = string?
```

### type TempDirContext

```luau
type TempDirContext = {
    read fs: {read temp_dir: (owner: unknown, parent: string?) -> string},
}
```

### type TempFileContext

```luau
type TempFileContext = {
    read fs: {read temp_file: (owner: unknown, parent: string?) -> string},
}
```

The [fs](fs.md) page describes the types that its functions use.
