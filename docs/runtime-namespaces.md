# Runtime namespaces and provider grants

The resolver maps a built-in import to one module identity. The CLI, REPL, Rust host and bundle use the same built-in module registration. The checker reads that module's strict Luau source or declaration. Native modules provide exports from the target VM and use Luau declarations for their types. Relative imports resolve from the importing file. A bundle follows literal imports at build time and includes their resolved identities.

## Trace a built-in module

Shipped Luau modules such as [`@fino/array`](../crates/fino/stdlib/array.luau) and Rust-backed modules such as `@fino/toml` share the same registry. A host supplies provider functions for modules that need capabilities such as disk or process access. TOML needs no optional grant.

1. Start with [`stdlib/toml.luau`](../crates/fino/stdlib/toml.luau) for the types and function signatures that callers see.
2. In [`src/stdlib.rs`](../crates/fino/src/stdlib.rs), `Module::named` maps `@fino/toml` to `Module::Toml`. `Module::source` supplies the declaration and `Module::native` selects `NativeModule::Toml`.
3. `NativeModule::initialize` calls `crate::toml::module(lua)` in [`src/toml.rs`](../crates/fino/src/toml.rs) to build the VM's read-only export table. The encoder lives in [`src/toml/encode.rs`](../crates/fino/src/toml/encode.rs).
4. Run `cargo test --locked -p fino --test toml` from the repository root. [`tests/toml.rs`](../crates/fino/tests/toml.rs) checks and runs the strict [decode](../crates/fino/examples/runtime-compat/fino-toml.luau) and [encode](../crates/fino/examples/runtime-compat/fino-toml-encode.luau) compatibility fixtures through the CLI and in a caller-owned VM. The [pinned comparisons](runtime-compatibility.md#toml-decoding) cover decoding and encoding with Lune and record that TOML is unavailable in the tested Lute release.

A module function that takes the script context starts with `check` from [`stdlib/context-check.luau`](../crates/fino/stdlib/context-check.luau), so a call without the context names the function and the caller's line. [`tests/missing_context.rs`](../crates/fino/tests/missing_context.rs) calls every function of the modules it lists without a context and checks that the error names it. Add a new module to that list. Pass `optional` to `check` where the module reports a missing capability itself.

## Proposing a namespace

Ship a new namespace when a real Luau workflow or a pinned compatibility requirement benefits from an API that Fino can support over time. Start with the caller. A short script and its expected result are enough to open the discussion. [Open a namespace proposal](https://github.com/joshrotenberg/fino/issues/new?template=namespace-proposal.yml)

| Question | What makes the case |
| --- | --- |
| Who needs it? | Show what a script or embedding host does today, where it falls short, and the smallest typed call that would improve it. For compatibility, name the upstream import, release, and behavior a migrating script relies on. |
| Where should it live? | Compare the closest Fino module and an available Luau or Lua package. Extend a module when the operation belongs to its existing contract. A separate package suits independently evolving APIs and application-specific policy. A compatibility import can delegate to an existing provider. |
| Why ship it with Fino? | A default built-in should earn its cost for ordinary scripts, embedded hosts, or a documented parity commitment. An opt-in extension suits a specialized workload or a substantial dependency. Explain what users gain from shipping it together and what it adds to the binary, platform support, dependencies, or ongoing maintenance. |
| Who implements it and who grants access? | Prefer Luau for portable library logic. Justify Rust with a concrete need such as OS access, resource ownership, an existing native library, or measured performance. Identify which capabilities a host grants and what the caller sees when one is missing. Enabling a build feature and granting runtime authority are separate decisions. |
| How would we know it works? | Give one observable success and one relevant failure. Outline how the same import and types would be checked and exercised in the CLI, a caller-owned VM, and a relocated bundle where applicable. For live resources, include interruption and cleanup. For parity, compare against the pinned upstream fixture. |

[Where the parts of Fino come from](origins.md) lists the modules that ship today and the suggested rule for their names. A new module needs a row there.

Record the decision on the issue with its rationale and the smallest next step. Keeping the current API is a valid outcome. If the answer depends on an unknown, name a bounded experiment and the result that would change the decision.

For example, the argparse review can try `journal replay review.db --limit 5` with the current argument list and with a Luau parser package. Can the checker catch a misspelled option field? Can the host report a bad limit and parse the next command in the same VM? Those results help decide whether Fino should ship a parser, document a package, or leave argument handling as it is. [Argparse review](https://github.com/joshrotenberg/fino/issues/82)

## Read-only Lune filesystem

Fino's `@lune/fs` compatibility subset exposes `readFile(path: string): string` and `readDir(path: string): {string}`. The first preserves file bytes. The second returns immediate entry names with the provider's directory ordering. Paths and I/O errors follow the supplied provider. Both operations use the same functions available through Fino's filesystem context. [Strict fixture](../crates/fino/examples/runtime-compat/lune-fs.luau)

The CLI already grants its disk filesystem to scripts, so it grants this namespace to script runs, tasks, the REPL and standalone executables. `fino check` and `fino build` use the same CLI profile. The analyzer reads declarations and the bundler stores the native module identity. Neither calls the filesystem capability to analyze or package the application. A bundled REPL can import modules in the entry's recorded dependency set.

For a Rust host, build the filesystem table in the caller's Lua VM and install it once before compiling or loading application code. Supply `read(path)` and `list(path)` with the shape used by `ctx.fs`. The installed namespace holds those two functions for the VM lifetime. A host can implement a rooted, in-memory or recording provider. It can leave the import unavailable by omitting the grant.

<!-- sample: source=crates/fino/tests/docs/embedding.rs -->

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

`@lune/process.exec(program, args?, options?)` maps to the host's existing `ctx.process.run` provider. It accepts a dense string argument array, `cwd`, a string-to-string `env` overlay, and one-shot `stdio.stdin` as a byte string or buffer. Omit `stdio`, pass `"default"`, or use the `"default"` mode for stdout and stderr in a capture table. It returns `ok`, `code`, `stdout`, and `stderr`. Nonzero exits return a result. Launch and provider failures raise. Following Lune 0.11.2, a signal exit has `ok = true` and `code = 0` when captured stderr is empty. If captured stderr contains any bytes, it has `ok = false` and `code = 1`. Use `@fino/process.run` to detect a signal.

Fino's CLI grants the namespace to the entry and its imports through its standard subprocess provider. The standard provider runs on Unix and requires UTF-8 argv, cwd and environment strings without NUL bytes. Its 16 MiB input ceiling and 1 MiB combined stdout and stderr limit apply to this adapter. Exceeding either raises a provider error. The pinned comparison ran on macOS arm64. Embedded hosts can supply a provider on other platforms. Shell selection, forwarded or inherited streams, deadlines as options, and live handles are outside this captured subset. The native process API exposes scope-owned live operations and configurable capture options.

<!-- sample: source=crates/fino/tests/docs/embedding.rs -->

```rust
let ctx = fino::standard_context(&lua, interrupt)?;
let provider = ctx.raw_get::<fino::mlua::Table>("process")?;
fino::install_lune_process(&lua, &provider)?;
let namespaces = fino::Namespaces::default().with_lune_process();
```

Grant the namespace once in the caller's VM before loading files. The checker and bundler need the matching profile. The grant captures just the provider's `run` function. [Provider and denied-import tests](../crates/fino/tests/lune_process.rs) · [Pinned comparison](runtime-compatibility.md#subprocesses)

`@fino/mcp` uses its own opt-in install step and is available for direct scripts. For literal `@fino/…` and `@lune/…` imports, the checker resolves names against Fino’s shipped module registry in every Luau checking mode. In an untyped Lua package, the checker resolves shipped names even inside guarded branches and deferred functions. It skips unknown names in those positions so the package can probe for optional dependencies.

As with relative paths, static discovery follows direct calls to the global `require` and respects local bindings. Replacing the global at runtime, including through `getfenv()`, is outside that analysis. At runtime the source loader also honors modules supplied by the host’s `require`, including host-registered names in these namespaces. [Local Lua dependencies](local-lua-dependencies.md) supply explicit package roots and exact aliases for additional named modules. To receive common resolution in the checker and bundler, a namespace needs a built-in identity and a declaration or source in the shared registry. [Registry](../crates/fino/src/stdlib.rs) · [Embedding and relocation tests](../crates/fino/tests/namespaces.rs)
