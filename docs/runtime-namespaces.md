# Runtime namespaces and provider grants

The resolver maps a built-in import to one module identity. The CLI, REPL, Rust host and bundle use the same built-in module registration. The checker reads that module's strict Luau source or declaration. Native modules provide exports from the target VM and use Luau declarations for their types. Relative imports resolve from the importing file. A bundle follows literal imports at build time and includes their resolved identities.

## Read-only Lune filesystem

Fino's `@lune/fs` compatibility subset exposes `readFile(path: string): string` and `readDir(path: string): {string}`. The first preserves file bytes. The second returns immediate entry names with the provider's directory ordering. Paths and I/O errors follow the supplied provider. Both operations use the same functions available through Fino's filesystem context. [Strict fixture](../crates/fino/examples/runtime-compat/lune-fs.luau)

The CLI already grants its disk filesystem to scripts, so it grants this namespace to script runs, tasks, the REPL and standalone executables. `fino check` and `fino build` use the same CLI profile. The analyzer reads declarations and the bundler stores the native module identity. Neither calls the filesystem capability to analyze or package the application. A bundled REPL can import modules in the entry's recorded dependency set.

For a Rust host, build the filesystem table in the caller's Lua VM and install it once before compiling or loading application code. Supply `read(path)` and `list(path)` with the shape used by `ctx.fs`. The installed namespace holds those two functions for the VM lifetime. A host can implement a rooted, in-memory or recording provider. It can leave the import unavailable by omitting the grant.

```rust
use fino::{Namespaces, mlua::Lua};

let lua = Lua::new();
let provider = fino::disk_filesystem(&lua)?;
fino::install_lune_fs(&lua, &provider)?;
let namespaces = Namespaces::default().with_lune_fs();
fino::check_file_with_namespaces(path, namespaces)?;
let entry = fino::load_entry(&lua, path)?;
```

Use `check_inline_with_namespaces` for inline source and `bundle::build_with_namespaces` to declare the target bundle's grants. Install those providers in an embedding VM before `bundle::load_entry`. It validates required native grants before running the bundled entry. The default Rust check and build APIs assume an embedding host with no optional namespaces. A checker profile describes the target and supplies no runtime authority.

`@fino/mcp` still uses its own opt-in install step and is available for direct scripts. The source loader keeps host-provided `require` for other external imports. To receive common resolution in the checker and bundler, a namespace needs a built-in identity and a declaration or source in the shared registry. [Registry](../crates/fino/src/stdlib.rs) · [Embedding and relocation tests](../crates/fino/tests/namespaces.rs)
