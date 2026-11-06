# Portable schema namespace

Implemented as ordinary Fennel, with no Rust host dependency, compiler plugins,
compiler changes, or runtime IO. The public schema and contract modules import
only their bundled portable core. The first three slices cover config records,
recursive data through explicit registries/references/sequences, and explicit
callback contracts. Codecs, generators and Rust tooling remain deferred.
An optional `finocchio.schema.diagnostic` module now renders these structured
reports with application-provided argument/result labels.

Start with the [portable quickstart](QUICKSTART.md) for config and callback
examples, expected failure output, and a reproducible package export from a
committed revision. The emitted package runs without a Fennel compiler or host.

## Try a config record

From the repository root, with Fennel 1.6.1 available:

```sh
fennel --add-fennel-path './portable/?.fnl' portable/examples/config.fnl
```

```fennel
(local s (require :finocchio.schema))
(local Config
  (s.compile
    [:record {:closed true}
     [:host [:string {:min-length 1}]]
     [:port [:integer {:min 1 :max 65535}]]
     [:log-level {:optional true} [:enum :debug :info :warn :error]]]))

(local config {:host "localhost" :port 8080})
(s.assert Config config) ; returns this same table
(s.validate Config config) ; true
(s.explain Config {:host "" :port "8080" :debug true})
```

The explanation is ordinary Lua data:

```fennel
{:kind :schema-validation
 :truncated false
 :problems
 [{:path [:host] :code :too-short :expected :min-length :limit 1}
  {:path [:port] :code :expected-integer :expected :integer}
  {:path [:debug] :code :unknown-field :expected :declared-field}]}
```

## Supported API

| Function | Behavior |
| --- | --- |
| `s.compile form options?` | Prepare an opaque schema handle and snapshot its definition/options. A handle can also be used as a child schema or as the form itself. |
| `s.registry definitions` | Prepare an opaque snapshot of named definitions. Validate every entry eagerly, including forward and mutual references. No global registry. |
| `s.validate schema value` | Boolean; may stop after establishing the first violation. Resource exhaustion raises a distinct error. |
| `s.explain schema value` | Nil when valid, otherwise a bounded report. Does not retain or print offending values. |
| `s.assert schema value` | Return the same value, or raise the same structured validation report produced by `explain`. |
| `s.form schema` | Return a detached canonical definition with explicit references. Recompiling references requires the original registry to preserve their meaning; definitions are not bundled into this form. |
| `c.wrap schema function parties` | From `finocchio.schema.contract`: return a function that validates exact argument/result counts and values, wraps direct callback/result functions, and reports blame. |

There is no coercion, default insertion, automatic freezing, or mandatory global
registry. Reusing a schema is safe from subsequent mutation of its original
definition or returned `form`. Schema handles have no supported mutation API;
writing fields into a handle does not change its private prepared definition.
This is not a security boundary against debug facilities or hostile native code.

### Forms

| Form | Meaning |
| --- | --- |
| `:string`, `:boolean`, `:number`, `:nil`, `:function` | Native Lua type check. Callable tables are not functions. `:number` includes NaN/infinities. |
| `:integer` | A finite whole-valued number, including an integral float. No string conversion. |
| `[:string {:min-length n}]` | Minimum byte length; n is a nonnegative finite integer. |
| `[:integer {:min a :max b}]` | Optional inclusive finite-integer bounds. |
| `[:enum scalar ...]` | Nonempty, distinct string/boolean/finite-number alternatives. Numeric equality follows Lua; `1` and `1.0` are duplicates. Nil, tables, functions and non-finite numbers are not enum literals. |
| `[:record options [key schema] [key options schema] ...]` | String-keyed table. Options may contain `:closed` boolean, default false. Field options may contain `:optional` boolean, default false. |
| `[:sequence schema]` | Native table whose stored keys are exactly the integers 1 through n. Empty tables are valid; holes and extra keys are invalid. |
| `[:ref name]` | Explicit reference to a definition in the registry supplied to `compile`. Names are nonempty strings; they do not shadow primitives. |
| `[:fn [:args schema ...] [:returns schema ...]]` | Fixed function signature, including zero-argument/result lists and explicit `:nil` positions. Each list supports up to 128 slots. Data validation only checks the value is an actual function; call checks require `c.wrap`. |

Record options are explicit: use `[:record {} ...]` for an open record. Unknown
forms/options, malformed or sparse definitions, duplicate fields, invalid bounds,
cyclic definitions and non-string field names are definition errors.

A required field must be stored and non-nil. False is a present value. A required
`:nil` field consequently cannot be satisfied by a native Lua table; a root
`:nil` schema can validate nil. An optional nil field can only be absent. There
is no null sentinel in this slice.

Records reject non-string keys even when open. Native tables are inspected with
raw access and iteration; `__index`, `__pairs`, `__len` and `__tostring` are not
used to validate them. Virtual fields do not count as stored fields. Metatable
presence alone does not make a table invalid.

Validation is point-in-time: an accepted table can later become invalid through
ordinary mutation. Paths use record field names and one-based numeric sequence
positions. Declared field problems
follow schema order; unknown string keys follow explicit byte ordering, independent
of locale. Non-string keys are summarized at the parent with `key-omitted=true`.

## Try recursive data

```sh
fennel --add-fennel-path './portable/?.fnl' portable/examples/tree.fnl
```

```fennel
(local definitions
  (s.registry
    {:tree/Node
     [:record {:closed true}
      [:label :string]
      [:children [:sequence [:ref :tree/Node]]]]}))
(local Node (s.compile [:ref :tree/Node] {:registry definitions}))
(local shared {:label "leaf" :children []})
(s.validate Node {:label "root" :children [shared shared]}) ; true

(s.explain Node {:label "root" :children [{:label false :children []}]})
;; problem: {:path [:children 1 :label]
;;           :code :expected-string :expected :string}
```

Registry preparation checks all definitions in byte-sorted name order. Missing
references fail with `unknown-reference`. Alias-only cycles (`A -> B -> A`) fail
with `unguarded-reference-cycle`. A cycle through a record, sequence or function
signature is a valid recursive schema. Directly cyclic schema *tables* remain `cyclic-definition`
errors: express schema recursion through names. Registry inputs and canonical
forms are detached; later mutation cannot change compiled meaning.

Finite trees and shared subtrees are accepted within traversal limits. A table
already active on the current structural traversal path produces `cyclic-value`;
it is removed from that active set when the traversal returns. This is not a
whole-object graph audit: undeclared values in an open record are not traversed.
Validation neither copies nor freezes data.

Sequences inspect raw keys before elements, never `#` or `ipairs` on input. An
invalid key produces one `invalid-sequence-key` problem at the sequence path,
with `key-omitted=true`. Otherwise a sparse table reports `sequence-hole` at its
first missing position. Shape errors stop element checking for that sequence;
valid shapes check elements in numeric order. Large indices do not cause loops
up to that index. False is a stored element. Setting a trailing element to nil
shortens a native sequence; Lua cannot distinguish that from an absent element.

### Composition and canonical forms

Compiled handles that contain references capture their registry. Composing one
automatically selects that registry when `compile` has no explicit registry.
All reference-bearing child handles must share the same registry identity;
mixing registries, or explicitly supplying a different one, raises
`registry-conflict`. This prevents silent rebinding, including when two registries
use the same names with different meanings. Reference-free handles compose as
before. All compiled children use the outer handle's validation limits.

`s.form` returns a finite description, such as `[:ref :tree/Node]`. To recreate
its meaning, use `(s.compile (s.form Node) {:registry definitions})`. Supplying a
different registry deliberately gives that *raw form* different bindings.

Registry entries may contain reference-free compiled handles. Importing a
reference-bearing handle directly into a new registry raises
`scoped-handle-in-registry`. To deliberately rebind a definition, pass its
`s.form` and include every referenced name in the new registry. Merging or
nesting independent registry scopes is outside this slice.

## Try callback contracts

```sh
fennel --add-fennel-path './portable/?.fnl' portable/examples/callback.fnl
```

```fennel
(local s (require :finocchio.schema))
(local c (require :finocchio.schema.contract))
(local Config (s.compile [:record {:closed true} [:host :string]]))
(local Event (s.compile [:record {:closed true} [:message :string]]))
(local Handler (s.compile [:fn [:args Event] [:returns :boolean]]))
(local Run (s.compile [:fn [:args Config Handler] [:returns :integer]]))

(fn implementation [config on-event]
  (if (on-event {:message config.host}) 1 0))
(local run (c.wrap Run implementation {:provider :runner :caller :application}))
(run {:host "localhost"} (fn [event] (> (# event.message) 0))) ; 1
```

`c.wrap` requires a compiled `:fn` schema (possibly reached through a reference),
an actual Lua function, and explicit `:provider`/`:caller` labels. Both labels
must be nonempty strings of at most 1,024 bytes; unknown options are errors.
Names are captured at wrapping time. They identify the declared parties, not
authenticated identities.

Argument checks run before implementation effects. Result checks run afterward
and cannot undo those effects. Counts include nil positions: `[:returns]` means
zero results, `[:returns :nil]` means one nil, and `[:returns :string :nil]` means
two results. No coercion, defaults, varargs or automatic data copying are added.
Counts are checked before packing values. Signature lists are dense schema lists;
nil data positions are written as the schema string `:nil`.

Direct argument slots with a `:fn` schema receive new callback wrappers. Their
caller/provider roles reverse: the application provides the callback and the
runner calls it. Direct function-valued results are also wrapped, retaining the
current provider/caller roles. This rule composes for callbacks that accept or
return functions. Stored wrappers keep their checks and blame after the outer
call returns. Recursive function-result schemas produce wrappers lazily.

| Failure in this example | Blame | Role at failing boundary |
| --- | --- | --- |
| Bad Config, non-function callback, or wrong root argument count | `:application` | `:caller` |
| Runner supplies bad Event or wrong callback argument count | `:runner` | `:caller` |
| Callback returns wrong value or count | `:application` | `:provider` |
| Runner returns wrong value or count | `:runner` | `:provider` |

For example, a bad callback Event yields an ordinary table error:

```fennel
{:kind :schema-contract
 :code :invalid-value
 :blame :runner :role :caller :phase :args
 :path [:args 2 :args]
 :problems [{:path [:args 2 :args 1 :message]
             :code :expected-string :expected :string}]
 :truncated false}
```

The error's `path` identifies the failing argument/result boundary. Each problem
adds its slot and data path. Nested callback/result prefixes remain visible.
`arity-mismatch` reports numeric `expected` and `actual` counts instead of
problems. A non-function implementation fails at wrap time with
`code=expected-function`, `phase=wrap`, empty `path`, and provider blame. Reports
never retain offending values. Application exceptions propagate unchanged,
including table identity and the runtime's native handling of `error(nil)`.

### Explicit contract boundaries

All non-function values keep their identity. A plain `:function` schema only
checks type and preserves function identity; `:fn` installs a wrapper only when
used directly in an argument/result slot. `s.validate`/`explain`/`assert` never
call or wrap a function, even with a `:fn` schema.

`c.wrap` rejects `:fn` schemas nested inside record/sequence slots with
`schema-usage / embedded-function-contract`, including through references.
Enforcing those contracts transparently would require container copying,
mutation, or proxies. Instead, explicitly wrap a field function and use a
`:function` field predicate when passing its container. Ordinary data validation
of such schemas still performs only function type checks.

Wrappers have different identities. Unwrapped aliases and internal recursion
can bypass them. Result validation prevents a tail call to the implementation.
Application code can catch contract errors; enforcement is not a sandbox.
Coroutine yield/resume is tested for ordinary Lua calls and nested callbacks on
the listed runtimes, including blame after resumption. Native callback/yield
restrictions remain those of the host and are not covered by those tests.

Work accounting is fresh for wrapper preparation, each argument boundary and
each result boundary; slots within a boundary share the budget. Data checks use
the enclosing schema's limits. `max-depth` also bounds nested callback/result
wrapper ancestry (root = 1), independently of data depth. It does not limit the
implementation's recursion or instruction count. Exceeding a contract work/depth
limit raises `schema-contract-limit` with no blame; it does not invent a value
violation. Problem caps bound value reports as in ordinary validation.

### Limits and errors

Compile options accept `:registry` plus the limits below. Each compile or
validation operation starts with fresh accounting. Composed schemas and their
reachable graphs are checked under the enclosing compile options. Registry
creation uses the fixed defaults below; raising compile limits does not raise
registry-creation limits.

| Option | Default | Accepted range |
| --- | --- | --- |
| `:max-depth` | 32 | 1–64 |
| `:max-work` | 10,000 logical traversal steps | 1–100,000 |
| `:max-problems` | 64 explanation problems | 1–128 |

During preparation, depth bounds syntax nesting, alias-chain length, and the
first discovery of each node in the linked schema graph. Recursive graph nodes
are visited once, not expanded forever. During validation, the root has depth 1;
each record field or sequence element adds 1. Following a reference does not add
data depth. Each reference visit still consumes work. The maximum-depth regression
checks a valid 64-level recursive sequence and a distinct limit error at level 65.

Registry/reference names, schema field names and enum strings are limited to
1,024 bytes. Oversized unknown
input keys are not copied into error paths; they are summarized at their parent.
Errors contain known paths, not unbounded user-provided values or strings.

Work counts schema traversal/linking, shape checks, fields and table keys; it is not an
instruction count, wall-clock deadline, total allocator cap or native-code sandbox.
Value strings are not copied or scanned by type/byte-length checks. Definition
snapshots and bounded diagnostic sorting still have normal Lua allocation costs.

`truncated=true` means explanation collection stopped upon reaching its problem
cap; it does not certify that another problem exists. Below the cap, false means
the relevant traversal completed. `validate` can return false early after a
proven violation; it is not a full diagnostic traversal.

Lua `pcall` catches table error objects with these kinds:

| Kind | Meaning |
| --- | --- |
| `schema-definition` | Malformed or unsupported schema/options; includes `code` and definition `path`. |
| `schema-definition-limit` | Definition exceeds work, depth, token or signature-arity limits. |
| `schema-validation-limit` | Validation did not finish within its work/depth limits. Never an ordinary false result. |
| `schema-validation` | `assert` found value violations; includes `problems` and `truncated`. |
| `schema-contract` | A wrapped call violates an argument/result obligation, or the wrapped implementation is not a function; includes declared-party blame. |
| `schema-contract-limit` | Contract preparation/checking exceeds work or depth limits; includes `code` and `path`, without blame. |
| `schema-usage` | Invalid handle, unsupported wrapper schema, embedded function contract, or invalid party labels/options. |

Use error fields for programs and `tostring(error)` for a short message. Actual
Lua allocator failures are not converted into guaranteed structured errors.

## Readable diagnostics

```fennel
(local d (require :finocchio.schema.diagnostic))
(local labels {:args [:config :visitor] :returns [:count]})
(d.format report labels)
;; contract violation: application at visitor.returns (provider)
;;   visitor.returns[1]: expected-boolean (expected boolean)

(d.path [:args 2 :returns 1] labels) ; "visitor.returns[1]"
```

Run a complete callback example with `timon examples --name diagnostic`, or
`lua portable/examples/run.lua diagnostic`. Both print the readable message and
the unchanged structured path `args.2.returns.1`.

| Function | Behavior |
| --- | --- |
| `d.path path labels?` | Render a dense path of string keys and positive integer positions. Empty paths render as `<root>`. |
| `d.format report labels?` | Render a recognized, well-shaped schema report. Return nil for nil, an unknown error kind, or a malformed report; do not stringify application errors. |

Labels are optional presentation data, not signature or schema metadata. `:args`
and `:returns` accept maps from slots 1–128 to nonempty strings of at most 1,024
bytes; ordinary dense Fennel vectors work too. Sparse maps leave unnamed slots
numeric. Only the first argument/result slot in a path is relabelled: nested
callback boundaries retain their own numeric positions. In `d.format`, labels
apply only to `schema-contract` and `schema-contract-limit`; a config field named
`args` never becomes an argument label. Reports and options are not mutated.

Identifier-like ASCII keys use dot notation; other keys use quoted brackets.
Quotes, backslashes, control bytes and non-ASCII bytes are escaped. This is a
plain-text diagnostic display, not a source expression, serialization format,
HTML renderer, or promise of stable prose. Continue consuming structured codes,
paths, roles and counts in programs. Labels identify caller-supplied names and
do not authenticate the source of a report.

The renderer preserves argument/result blame, exact arity counts, problem order,
numeric bounds, omitted-key markers and the report's problem-limit notice.
Validation/contract limits say `validation incomplete`; they do not invent blame
or assert that an unvalidated value is invalid. Definition and usage errors retain
their kind, code and path. Offending values and unrelated fields are ignored.
Raw reads avoid calling input metatables, getters or `__tostring`.

Presentation is bounded independently of validation: at most 256 path segments,
128 problems, and 1,024 bytes per string field. Paths render at most 4,096 bytes
and whole reports at most 16,384 bytes, including explicit `path truncated` or
`diagnostic output truncated` markers. Display truncation does not change the
structured report or its `truncated` field. Invalid path arguments raise
`schema-usage / invalid-diagnostic-path`; invalid label options raise
`invalid-diagnostic-options` or `invalid-diagnostic-label`. These limits are not
a native allocator sandbox. Applications retain responsibility for handling
unrecognized errors when `d.format` returns nil.

## Run the tests

### Timon tasks

From the repository root, review `.timon/tasks.lua` and, if Timon requests it,
run `timon trust` yourself to enable this project's tasks. Trust is a local user
decision; the tasks do not set it automatically.

```sh
timon tasks
timon check                       # portable tests, then all examples; uses lua
timon test --lua luajit            # choose an existing interpreter
timon examples --name config
timon examples --name tree
timon examples --name callback --lua luajit
timon examples --name diagnostic
timon --dry-run check              # show the dependency plan without running it
```

`test` and `examples` accept `--lua` (default `lua`, including an absolute path to
an interpreter). The tasks select that interpreter explicitly; use `--lua`
instead of `FINOCCHIO_LUA` with Timon. `check` runs both tasks with their defaults.
No Rust build, provider call, installation, or network request is part of these
tasks. The schema library and emitted Lua do not depend on Timon.

The examples use the vendored Fennel 1.6.1 module and the local portable sources,
with ambient Lua module paths disabled. They can also run without Timon or an
installed Fennel executable:

```sh
lua portable/examples/run.lua          # all four examples
lua portable/examples/run.lua callback
```

### Direct test launcher

```sh
sh portable/test.sh
FINOCCHIO_LUA=lua5.4 sh portable/test.sh
FINOCCHIO_LUA=luajit sh portable/test.sh
```

Only an existing Lua interpreter and a SHA256 utility are needed. The launcher
checks the vendored Fennel 1.6.1 compiler/license hashes and uses that exact
compiler, not an installed Fennel executable. Every invocation runs 164 behavioral
cases (46 config/core + 37 recursive/sequence + 55 contract + 26 diagnostic) twice: source loading, then
generated Lua in a fresh interpreter with no
Fennel searcher, native-module path or Fennel module available. Temporary output
is isolated under `target/` and removed on exit. A separate fresh interpreter
also runs the emitted diagnostic module with empty module paths and no schema
core loaded. Rust is not built or tested.

The test-only `tests/lua-runner.c` can execute scripts against a cached Lua 5.4
source library if no 5.4 CLI is installed. It exposes standard libraries but is
not a full Lua command-line implementation or a Finocchio host. To reproduce
that optional route, compile it with the library's C sources (excluding the
upstream `lua.c` and `luac.c` entry points), include directory, and `-lm`, then
set `FINOCCHIO_LUA` to the resulting executable. It does not download or install
Lua. The normal test route remains an existing interpreter.

Tests cover config success/failure and boundary values, optional/false/missing
fields, open/closed records, precise nested paths, byte ordering, schema and
canonical-form isolation, raw traversal without metatable calls, invalid schema
definitions, structured failures, and explicit resource limits. Recursive cases
cover forward/mutual references, alias rejection, registry snapshots and scope,
shared versus cyclic data, sparse/extra-key sequences, numeric paths, collection
of registry handles, and exact depth boundaries. Contract cases cover all four
blame directions, exact counts and nils, retained callbacks, higher-order and
returned functions, signature limits, container boundaries, unchanged application
errors, resource limits, and coroutine suspension/resumption. Diagnostic cases
cover application labels, all blame directions, malformed reports, raw access,
escaping, exact arity, immutable report paths and explicit display limits.

## Emit Lua for an existing Lua application

```sh
mkdir -p target/schema-demo/finocchio/schema
fennel --compile portable/finocchio/schema.fnl > target/schema-demo/finocchio/schema.lua
fennel --compile portable/finocchio/schema/core.fnl > target/schema-demo/finocchio/schema/core.lua
fennel --compile portable/finocchio/schema/contract.fnl > target/schema-demo/finocchio/schema/contract.lua
fennel --compile portable/finocchio/schema/diagnostic.fnl > target/schema-demo/finocchio/schema/diagnostic.lua
fennel --compile portable/examples/config.fnl > target/schema-demo/config.lua
fennel --compile portable/examples/callback.fnl > target/schema-demo/callback.lua
fennel --compile portable/examples/diagnostic.fnl > target/schema-demo/diagnostic.lua
(cd target/schema-demo && lua config.lua)
(cd target/schema-demo && lua callback.lua)
(cd target/schema-demo && lua diagnostic.lua)
```

Ship the three generated library files together. The public module names are
`finocchio.schema` and `finocchio.schema.contract`; they share private schema
state in the bundled `finocchio.schema.core`. There are no external runtime
dependencies beyond standard Lua libraries, and no Fennel runtime or Rust host
is required. Include the optional fourth module, `finocchio.schema.diagnostic`,
when an application imports it. The formatter has no imports and does not become
a dependency of schema validation or contracts. Generated files remain build artifacts.
The existing restricted Rust `Program` environment is a separate integration;
this change does not add schema imports or capabilities to that environment.
