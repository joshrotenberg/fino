# Local Lua dependencies

Fino resolves a script's named Lua dependencies from the nearest `fino.modules.toml` at or above the entry file. The checker, CLI and embedded Rust loader use the same map. Inline evaluation starts discovery from its working directory. The map applies to the entire import graph, including dependency files stored outside the project.

```toml
[packages]
codex_wrapper = { root = "vendor/codex-wrapper-lua/lua", untyped = true }
claude_wrapper = { root = "vendor/claude-wrapper-lua/lua", untyped = true }

[aliases]
luv = "@fino/lua-wrapper-host/luv"
dkjson = "@fino/lua-wrapper-host/dkjson"
"codex_wrapper.posix_stdin" = "@fino/lua-wrapper-host/posix-stdin"
"claude_wrapper.posix_stdin" = "@fino/lua-wrapper-host/posix-stdin"
```

Roots are relative to the manifest. A package matches the first segment of a dotted import. For example, `require("codex_wrapper.client")` searches under its root for `codex_wrapper/client.lua`, its Luau counterpart, or a module directory with an `init` file. Exact aliases take precedence over package roots. An alias can target a built-in Fino namespace or a path beginning with `./` or `../` relative to the manifest. Fino's normal missing and ambiguous module errors apply. Module instances are shared by canonical file within one manifest and isolated across different manifests in the same VM.

`untyped = true` lets legacy Lua packages keep function-local deferred imports and exposes their unchecked exports to Luau callers. The checker still parses source, resolves literal dependencies, checks eager and mixed-kind import cycles, and honors authored checking directives. Undeclared literal imports in straight-line Lua initialization are reported during checking. A guarded or deferred optional import can still be resolved when it runs. Authored Luau keeps its regular checking mode. Run with a fresh VM after editing dependency declarations. Source and bytecode bundles can follow statically resolved names. The wrappers use dynamic imports and are qualified here through source loading.

## Scoped wrapper host

Require `@fino/lua-wrapper-host` and call `scope(ctx, settings, body)` to give a wrapper a Fino task scope. The settings provide a working directory, an optional environment view for `luv.os_environ`, and a `spawn(scope, binary, args, options)` callback. The caller chooses the executable and environment policy and returns a Fino live child handle. The supplied scope owns the child, timers and callbacks. The `luv` and POSIX stdin aliases select the current wrapper scope at use time. Cached wrapper modules can serve successive scopes in the same VM. Adapter methods and returned timer, pipe, and child handles are bound to their originating scope. A nested or later scope cannot use them.

The adapter supplies the process, timer, pipe and JSON operations exercised by the pinned wrappers. The shared example grants only its synthetic child programs. [Reproduction and launch policy](../crates/fino/examples/codex-wrapper-fixture/README.md)
