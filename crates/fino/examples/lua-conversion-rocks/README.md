# Lua conversion with pinned LuaRocks packages

This qualification uses `luassert` 1.9.0-1 and its transitive dependency `say` 1.4.1-3. A strict Luau entry calls a Lua 5.4 bridge with a `<const>` value. The bridge uses the Lua 5.1 packages to verify that value and format an intentional assertion failure in English and French. [luassert release](https://luarocks.org/modules/lunarmodules/luassert/1.9.0-1) · [say release](https://luarocks.org/modules/lunarmodules/say/1.4.1-3)

From the repository root on a platform supported by `fino build`, build both CLI configurations and run the Python fixture.

```sh
cargo build --locked -p fino --features lua-conversion --target-dir target/lua-enabled
cargo build --locked -p fino --target-dir target/lua-disabled
python3 scripts/lua_conversion_compat.py target/lua-enabled/debug/fino target/lua-disabled/debug/fino
```

Pass `--archives DIRECTORY` to use local copies of `luassert-1.9.0-1.src.rock` and `say-1.4.1-3.src.rock`. The script verifies SHA-256 for both archives and prepares a temporary project without executing the rockspecs.

The fixture maps the rocks' declared Lua modules and aliases to relative imports. Its local host adapter provides the parts of `debug`, `io` and `package.config` used by these assertions and disables the optional terminal formatter. It keeps the upstream packages out of Fino's default runtime and exercises the resulting project through the production CLI.

The script checks on-load conversion and uses `fino convert --json` to emit the same modules ahead of time. The feature-disabled binary checks, runs, and builds those emitted modules. Both paths preserve the strict caller's type error, the intentional Lua failure at `check-values.lua:7`, and the Luau call at `main.luau:8`. A source bundle and a bytecode bundle repeat the runtime checks after both source trees have been deleted.

The checker can stage cycles entirely within `.lua` modules whose first directive is `--!nocheck`. This lets packages retain imports deferred inside functions. Fino still detects cycles it encounters while executing module initializers.
