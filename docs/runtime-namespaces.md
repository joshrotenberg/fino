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

## Captured Lune processes

`@lune/process.exec(program, args?, options?)` maps to the host's existing `ctx.process.run` provider. It accepts a dense string argument array, `cwd`, a string-to-string `env` overlay, and one-shot `stdio.stdin` as a byte string or buffer. Omit `stdio`, pass `"default"`, or use the `"default"` mode for stdout and stderr in a capture table. It returns `ok`, `code`, `stdout`, and `stderr`. Nonzero exits return a result. Launch and provider failures raise. Following Lune 0.11.2, a signal exit has `ok = true` and `code = 0`.

Fino's CLI grants the namespace to the entry and its imports through its standard subprocess provider. The standard provider runs on Unix and requires UTF-8 argv, cwd and environment strings without NUL bytes. Its 16 MiB input ceiling and 1 MiB combined stdout and stderr limit apply to this adapter. Exceeding either raises a provider error. The pinned comparison ran on macOS arm64. Embedded hosts can supply a provider on other platforms. Shell selection, forwarded or inherited streams, deadlines as options, and live handles are outside this captured subset. The native process API exposes scope-owned live operations and configurable capture options.

```rust
let ctx = fino::standard_context(&lua, interrupt)?;
let provider = ctx.raw_get::<fino::mlua::Table>("process")?;
fino::install_lune_process(&lua, &provider)?;
let namespaces = fino::Namespaces::default().with_lune_process();
```

Grant the namespace once in the caller's VM before loading files. The checker and bundler need the matching profile. The grant captures just the provider's `run` function. [Provider and denied-import tests](../crates/fino/tests/lune_process.rs) · [Pinned comparison](runtime-compatibility.md#subprocesses)

`@fino/mcp` uses its own opt-in install step and is available for direct scripts. The source loader keeps host-provided `require` for unrecognized `@` imports. [Local Lua dependencies](local-lua-dependencies.md) supply explicit package roots and exact aliases for additional named modules. To receive common resolution in the checker and bundler, a namespace needs a built-in identity and a declaration or source in the shared registry. [Registry](../crates/fino/src/stdlib.rs) · [Embedding and relocation tests](../crates/fino/tests/namespaces.rs)
