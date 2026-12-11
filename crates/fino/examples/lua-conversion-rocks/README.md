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

The script checks on-load conversion and uses `fino convert --json` to emit the same modules ahead of time. The feature-disabled binary checks, runs, and builds those emitted modules. Both paths preserve the strict caller's type error, the intentional Lua failure at `check-values.lua:7`, and the Luau call at `main.luau:8`. The source and bytecode executables move to a separate recipient directory and repeat the runtime checks after deleting the original build directory and source trees.

The checker permits cycles within a group of mutually reachable converted Lua modules when removing imports deferred inside functions leaves an acyclic graph. It rejects cycles involving handwritten Luau or ordinary unmarked Lua and catches direct eager cycles between converted modules. The runtime also detects initializer cycles reached through indirect calls.

The fixture also checks a marked Lua module with a shebang. The emitted Luau retains its physical line numbers and imports in both `.lua` and `.luau` files with conversion disabled.

## Compare with stock Lua

Use the two Fino binaries built above and stock Lua 5.1.5 and 5.4.8. Lua publishes release archives and SHA-256 checksums. Each interpreter can be built from its checked archive with `make generic`. [Lua release archives](https://www.lua.org/ftp/)

```sh
python3 -B scripts/lua_conversion_conformance.py \
  target/lua-enabled/debug/fino target/lua-disabled/debug/fino \
  --lua51 /path/to/lua-5.1.5/src/lua --lua54 /path/to/lua-5.4.8/src/lua
```

The runner compares stock Lua to on-load conversion and to ahead-of-time output executed with conversion disabled. It checks legacy Lua 5.1 escapes, Lua 5.4 hex and whitespace escapes, source maps, and unsupported constructs. The Lua 5.4 large-integer example records its existing precision difference explicitly.

## Qualify named LuaRocks dependencies

Lunajson 1.2.3-1 uses a root module and three transitive modules. The fixture adds dialect headers to the SHA-256-pinned sources and preserves the package's import names. Its `fino.modules.toml` maps the package and provides an alternate alias for the root module. [Lunajson release](https://luarocks.org/modules/grafi/lunajson/1.2.3-1) · [Dependency maps](../../../../docs/local-lua-dependencies.md)

```sh
python3 -B scripts/lua_conversion_named_compat.py \
  target/lua-enabled/debug/fino target/lua-disabled/debug/fino
```

Pass `--archives DIRECTORY` for a local copy of `lunajson-1.2.3-1.src.rock`. Both paths exercise decoding, encoding, SAX parsing from a string, strict caller checks, alias identity, and an authored decoder failure. The fixture moves the source and bytecode executables to a separate recipient directory and tests them after removing the build directory, sources, and dependency manifests.

Lunajson's SAX module captures `io.open` when it loads. The fixture supplies a temporary `io.open` function that rejects file access, then restores the VM's previous `io` after loading the package. The JSON and SAX string APIs need no file access.

## Measure conversion overhead

```sh
cargo build --release --locked -p fino --features lua-conversion --bin fino --example bench_lua_conversion
python3 -B scripts/bench_lua_conversion.py target/release/fino --revision "$(git rev-parse HEAD)" > lua-conversion-timings.json
```

The benchmark uses Python 3.11 or newer, reuses the pinned fixture, and accepts the same `--archives` option. It measures in-memory conversion and bytecode compilation for one small Lua bridge and all 31 Lua files. It also measures a French assertion in paired fresh processes with warm file caches and repeated English assertions after module load. Both CLI paths use the same release binary. Sample timing excludes fixture preparation and ahead-of-time conversion.

The JSON records medians, p10 and p90, and the paired difference between on-load and preconverted runs. Compare `cli.launch_ms.on_load_minus_preconverted.median` across runs on the same machine. The initial release run used an Apple M4 Pro. [Initial release run](release-baseline.json)

## Release qualification

Run this recipe from the repository root in a POSIX-compatible shell. On Windows, open Git Bash and use the native Windows Rust toolchain, Python, and stock Lua executables. Use Python 3.11 or newer and stock Lua 5.1.5 and 5.4.8.

Set these values on macOS or Linux, replacing the example Lua paths with your own.

```sh
python=python3
exe=
lua51='/path/to/lua-5.1.5/src/lua'
lua54='/path/to/lua-5.4.8/src/lua'
```

Set these values in Git Bash on Windows. Use forward slashes in native Windows paths and point `python` to your Python executable if `python.exe` is outside PATH. The `exe` suffix applies to both Fino runners and their Rust examples.

```sh
python=python.exe
exe=.exe
lua51='C:/path/to/lua-5.1.5/src/lua.exe'
lua54='C:/path/to/lua-5.4.8/src/lua.exe'
```

Git checks out the Lua and Luau fixtures and dependency manifest with LF endings. The scripts preserve those bytes. The conformance check normalizes CRLF from stock Lua's Windows stdout and compares Fino's stdout byte for byte.

```sh
enabled="target/lua-enabled/release/fino$exe"
disabled="target/lua-disabled/release/fino$exe"
emit_graph="target/lua-enabled/release/examples/lua_graph_bundle$exe"
run_graph="target/lua-disabled/release/examples/lua_graph_bundle$exe"

"$python" -B -m unittest discover -s scripts -p test_lua_conversion_conformance.py
cargo build --locked --release -p fino --features lua-conversion \
  --target-dir target/lua-enabled --bin fino --example lua_graph_bundle --example bench_lua_conversion
cargo build --locked --release -p fino \
  --target-dir target/lua-disabled --bin fino --example lua_graph_bundle

"$python" -B scripts/lua_conversion_conformance.py "$enabled" "$disabled" \
  --lua51 "$lua51" --lua54 "$lua54"
"$python" -B scripts/lua_conversion_compat.py "$enabled" "$disabled"
"$python" -B scripts/lua_conversion_named_compat.py "$enabled" "$disabled"

"$emit_graph" emit target/lua-enabled/graph.fino > target/lua-enabled/graph.map.json
"$run_graph" run target/lua-enabled/graph.fino

"$python" -B scripts/bench_lua_conversion.py "$enabled" --revision "$(git rev-parse HEAD)" \
  > lua-conversion-timings.json
```

Repeat the graph emission to a second path and compare the bundle and map byte for byte. The feature-disabled consumer should print `42`. Keep the timing JSON with the platform and measured revision. [Qualification results](../../../../docs/runtime-qualification.md#optional-lua-conversion)
