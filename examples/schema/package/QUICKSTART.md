# Portable schemas and callback contracts

This guide is for the toolkit checkout. If you already have an exported package,
start with its `README.md` instead.

Finocchio adds explicit runtime schemas and function contracts to ordinary
Fennel. The examples use stock Fennel 1.6.1 and native Lua tables/functions.
There is no new syntax, static type checker, implicit immutability or Rust host.

From the repository root, you need an existing Lua interpreter. The source
launcher uses the compiler already vendored in this checkout; no Fennel CLI,
Timon, network access or installation is required. This workflow is checked on
Lua 5.5.1, LuaJIT 2.1 and a test-only Lua 5.4.9 runner.

## Validate a configuration

```sh
lua portable/quickstart/run.lua config
```

Output: `config=localhost:8080`.

The runnable [example](quickstart/example.fnl) defines:

```fennel
(local s (require :finocchio.schema))
(local Config
  (s.compile [:record {:closed true}
              [:host [:string {:min-length 1}]]
              [:port [:integer {:min 1 :max 65535}]]]))

(local config {:host "localhost" :port 8080})
(s.assert Config config)
```

`assert` returns the same table on success and raises a structured report on
failure. `s.validate` returns a boolean for ordinary validity; `s.explain` returns
nil or a report. No API coerces values, supplies defaults, copies or freezes the
input. An accepted table can become invalid after mutation.

```sh
lua portable/quickstart/run.lua bad-config
```

This deliberately exits **1**, with no stdout. Stderr:

```text
invalid data
  host: too-short (expected min-length; limit=1)
  port: expected-integer (expected integer)
  debug: unknown-field (expected declared-field)
```

The example's Lua CLI adapter catches the report and uses the optional diagnostic
formatter. The library itself neither prints nor exits.

## Check a callback at its boundary

```sh
lua portable/quickstart/run.lua callback
```

Output:

```text
visit=localhost:8080
accepted=1
```

With `Config` from above, the relevant definitions are:

```fennel
(local c (require :finocchio.schema.contract))
(local Visitor (s.compile [:fn [:args :string] [:returns :boolean]]))
(local Visit (s.compile [:fn [:args Config Visitor] [:returns :integer]]))

(fn implementation [config visitor]
  (if (visitor (.. config.host ":" config.port)) 1 0))
(local visit
  (c.wrap Visit implementation {:provider :service :caller :application}))

(visit config (fn [address] (print (.. "visit=" address)) true))
```

The wrapper checks exact argument and result counts, including nil positions.
Passing a function to `s.validate` only checks its type; call-time checks require
`c.wrap`. Here `Visit` explicitly declares the callback slot, so it gets wrapped
as it crosses the boundary. Data tables retain their identity.

```sh
lua portable/quickstart/run.lua bad-callback
```

This callback prints `visit=localhost:8080`, then returns `"yes"` instead of a
boolean. The command exits **1** without printing `accepted=1`. Stderr:

```text
contract violation: application at visitor.returns (provider)
  visitor.returns[1]: expected-boolean (expected boolean)
```

The application supplies the callback, so it is responsible for its bad result.
If the service supplied a bad callback argument, blame would instead point to
the service. Argument checks precede implementation effects; result checks follow
them and cannot roll effects back. Names such as `visitor` are display labels
supplied by the CLI adapter, not changes to the structured report path.

## Distinguish invalid data from incomplete validation

```sh
lua portable/quickstart/run.lua limit
```

This deliberately exits **1**, with no stdout and stderr:

```text
validation incomplete: max-work at [32]
```

The example validates 34 integers with `:max-work 100`. Shape scans and element
checks consume that budget. Limits raise distinct structured errors even through
`s.validate`; they do not mean the data is invalid and do not assign blame.
Defaults are `:max-work 10000`, `:max-depth 32` and `:max-problems 64`. See the
[API guide](README.md#limits-and-errors) for semantics and ceilings. These limits
are not a CPU timeout, memory quota or sandbox.

## Export a committed package

Export additionally needs Python 3.9+ and Git. Run from the toolkit root:

```sh
python3 portable/package.py --ref HEAD --lua lua --out target/schema-package
```

The exporter reads the selected commit's files, including the pinned compiler.
Uncommitted library/example edits are excluded. The exporter script itself must
match that revision; commit edits before exporting, or run the exporter from
the desired checkout. Replace `HEAD` with a commit hash when saving a dependency
pin. The JSON result identifies the resolved revision and manifest SHA256.

The output directory must not already exist. On compilation failure, any partial
directory is left for inspection without a completed manifest; use a fresh path
after fixing the cause. There is no install, remote publication or package
manager operation.

```sh
lua target/schema-package/run.lua config
```

```sh
lua target/schema-package/run.lua callback
```

These run generated Lua with the same outputs. Copy the directory to another
location and invoke its `run.lua`; paths are relative to the launcher. It needs
only standard Lua libraries. The package includes:

- `src/finocchio/…`: portable Fennel library sources for an existing Fennel build;
- `lua/finocchio/…`: four generated Lua modules, including diagnostics;
- `examples/`: Fennel example source, emitted Lua and the example CLI adapter;
- `README.md`, source guides, provenance/content hashes in `manifest.json`, and
  MIT/Apache-2.0 and compiler license notices.

No compiler, Python code, Rust code or Timon runtime is shipped. The manifest
records bytes and provenance; it is not a signature or an untrusted-code sandbox.

Exporting the same revision with the same compiler into another fresh directory
must reproduce all package files, including the manifest:

```sh
python3 portable/package.py --ref HEAD --lua lua --out target/schema-package-copy
```

The package README shows how to import the modules into your own application.
For recursive records, registries, sequences, higher-order contracts and detailed
error behavior, continue with the [API guide](README.md). The repository's
`portable/tests/package.py` verifies this guide's shell commands, failure exits,
package reproduction and relocation; it can be run through Timon.
