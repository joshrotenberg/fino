# Local portable Finocchio schema package

This is a development snapshot, not a published release. `manifest.json` records
the exact source commit, stock Fennel compiler version/hashes and every package
file's SHA256. Preserve the MIT OR Apache-2.0 notices when redistributing the
library. `FENNEL-LICENSE` records the build compiler's license; the compiler is
not included.

## Run the examples

From this package directory, with an existing Lua interpreter:

```sh
lua run.lua config
```

Output: `config=localhost:8080`.

```sh
lua run.lua callback
```

Output:

```text
visit=localhost:8080
accepted=1
```

Three intentional failures exit 1:

```sh
lua run.lua bad-config
```

No stdout; stderr reports an empty host, a non-integer port and an unknown field.

```sh
lua run.lua bad-callback
```

Prints `visit=localhost:8080`, then reports the application's invalid callback
result at `visitor.returns[1]`. Result validation does not undo that print.

```sh
lua run.lua limit
```

No stdout; stderr is `validation incomplete: max-work at [32]`. Budget exhaustion
is a distinct raised error, not a false validation result.

The examples are ordinary Fennel in `examples/quickstart.fnl`. Their generated
Lua runs without a Fennel compiler, source files, Python, Rust or Timon. `run.lua`
anchors module paths to its own directory and ignores ambient module paths.

## Use in an existing application

For Fennel, include `src/?.fnl` in your existing Fennel module search path and
import `finocchio.schema` or `finocchio.schema.contract`. If you emit Lua, compile
the library modules along with your application using stock Fennel. No compiler
extension is required.

For Lua, add the package's `lua/?.lua` to your application's `package.path`, then:

```lua
local s = require("finocchio.schema")
local c = require("finocchio.schema.contract")
local Config = s.compile({"record", {closed=true},
                         {"host", {"string", {["min-length"]=1}}},
                         {"port", {"integer", {min=1, max=65535}}}})
local config = {host="localhost", port=8080}
assert(rawequal(s.assert(Config, config), config))
local echo = c.wrap(s.compile({"fn", {"args", "string"}, {"returns", "string"}}),
                    function(text) return text end,
                    {provider="service", caller="application"})
assert(echo("hello") == "hello")
```

This is the same schema data and API exposed by the Fennel modules. All numbers,
tables, functions and mutations retain Lua behavior; validation is explicit.
There is no static type checking, coercion, default insertion or data freezing.

Ship `schema.lua`, `schema/core.lua` and `schema/contract.lua` together for
contracts. Include `schema/diagnostic.lua` when your application imports the
optional formatter. Schema/contract state is private to the shared core module.
Loading multiple unrelated copies of that module is not a supported way to mix
their handles.

`UPSTREAM-GUIDE.md` and `QUICKSTART.md` preserve the source checkout guides.
Their `portable/` paths refer to that checkout, not this package. The runnable
commands above are local to this package. The manifest is a content/provenance
record, not a signature; use a trusted revision and export.
