# Script arguments in Fino

**Recommendation for #82.** Keep `host.arguments(...)` and raw task argv. For a user-facing command that needs named flags, start with a project-local pure Luau parser that returns a concrete result and accepts an explicit string list. The two small grammars in this spike show the caller and host contract. A separate package becomes worthwhile if another real tool needs the same token grammar, help and diagnostics. Neither step needs a Rust parser or a built-in namespace.

The existing file-summary task selects behavior through named tasks such as `csv` and `glob`. The PR reviewer already validates a fixed positional machine interface, including ranges, SHAs and its timeout. Preserve these callers. A human-facing file-summary command could use `src -r --format csv` to select three values. A future journal replay command could replace indexing, conversion and manual arity checks with a typed database and limit. These examples exercise parsing only. They do not traverse a directory or replay a journal. [File-summary tasks](../../crates/fino/examples/file-summary/main.luau) · [PR reviewer](../../scripts/pr-review.luau)

## What reaches the caller

Fino constructs a one-based list of strings after the entry path, named task or inline source. A file and a named task both received `--help`, `--`, an empty string and `-i` verbatim. `fino -e SOURCE -- -e 'two words'` forwarded all three tokens. A leading `fino -- FILE` attempted to open a file named `--`. In contrast, the experiment's parser interprets a delivered `--` so `file-summary -- --help` selects the literal directory `--help`. Existing manifest-task, inline and script tests also passed. [CLI dispatch](../../crates/fino/src/main.rs) · [Task passthrough](../../crates/fino/tests/project_tasks.rs) · [Argv probe](argv.luau)

Lune 0.11.2 exposed the script tail via `@lune/process.args` and the disk script could not import `@lune/cli`. Lute 1.0.0's `@std/process.args` included the script path first. Its source tree contains a pure Luau CLI battery used by its tools. A standalone disk script could not resolve `@batteries/cli` by default, so the probe imported the pinned battery by a relative path. [Lune process source](https://github.com/lune-org/lune/tree/v0.11.2/crates/lune-std-process) · [Lute battery](https://github.com/luau-lang/lute/blob/a4fbce2b78fe307878c2dfe594e753c33a574836/batteries/cli.luau)

## Two commands, five approaches

All five approaches produced `src true csv` for `file-summary src -r --format csv` and `review.db 5` for `journal replay review.db --limit 5`. Omitting the options produced `src false text` and `review.db 10`. The comparison bounds replay limits to the contiguous exact positive integer range shared by Luau and Lua, 1 through 9,007,199,254,740,991. Each adapter checks the original decimal digits before converting the token. They are small independent grammars with different policies for untested tokens.

| Approach | Declarations and caller work | Help, errors and embedding |
| --- | --- | --- |
| Current argv plus application Luau | The application consumes positionals and flags, validates choices and numbers, and constructs concrete typed records. | Usage is written by hand. The parser returns a tagged `help` or `error` value. The same entry used injected output and parsed again in a caller-owned VM. |
| Earlier `fino.cli` table | Declares a flag or string option and its alias. The caller selects `replay`, enforces exactly one operand, sets defaults, checks the choice and converts the number. | `help(spec)` returns text. Its generated operand is optional/repeatable although the caller requires exactly one. Unknown options produce a structured `kind="argument"` failure. The choice and numeric errors in these examples come from the caller. |
| LuaRocks argparse 0.7.2 builder | Declares a required positional, flags, choices, defaults, the replay subcommand and a numeric converter. The converter validates the decimal token and checks the range. | `get_help()` returns text. Disable automatic help even on subcommands and handle explicit help requests before `pparse(argv)`. Upstream's default help action prints and calls `os.exit`. The checker reported unknown global `io` inside the unmodified engine; its dynamic result supplies no command-specific type. |
| Lute 1.0.0 battery | Declares positional/flag/option, aliases and string defaults. `get(name)` returns `string?`. Caller dispatches replay and validates numbers and choices. | `usage()` returns a line, `help()` prints, and the probe reports invalid inputs via an assertion. On a reused parser a previously set flag remained set after parsing an empty list. Construct fresh parser state for independent requests. |
| pesde `4x8matrix/cli_builder` 0.2.1 | Declares the command tree, required arguments, choices, defaults, named aliases and value types. Its native number conversion rounded the input `9007199254740990.5` before the callback could reject it. The exact-integer fixture takes the limit as a string, checks the digits, and supplies the domain diagnostic and status 2. Callback context holds string-keyed maps of union values. | Generated help and usage errors go to configurable output. `run(argv)` returned status 0 or 2. Lune ran the stock package. Fino ran the same builders through direct relative imports; its resolver failed on the stock facade's `@self/builders/argument`. |

[Earlier wrapper](../../lua/fino/cli.lua) · [Pinned Lua parser](../../vendor/argparse/manifest.json) · [Lua and wrapper cases](legacy-examples.lua) · [Lute cases](lute-battery.luau) · [Luau package cases](lune-builder.luau) · [Published package](https://pesde.dev/packages/4x8matrix/cli_builder/0.2.1/any)

The Lua and earlier-wrapper cases ran in ordinary Lua 5.5.1 and in Fino's Luau VM. For the latter, the verifier copied the vendored engine bytes to a `.luau` filename and changed the wrapper's private import to a relative path. For the published Luau package it retained every upstream module and bypassed the facade by importing four builders directly. This measures the portability of the exercised paths. [Verifier](verify.py)

## Strict types and host behavior

`commands.parse(argv)` returns a union that the application declares. Inside the `args.kind == "replay"` branch, `local limit: number = args.limit` passed. `args.limt` and assigning `args.limit` to a string both failed `fino check`. The numeric contract comes from checking the input and constructing a `ReplayArgs` record. The caller only narrows on `kind`.

The same checker accepted `ctx.commandOptions.limt` in the published builder's actual `CommandContext` and rejected assigning `ctx.commandOptions.limit` directly to a number. Its value type includes strings, booleans, numbers and arrays. Lute's `p:get("limt")` also passed as `string?`. Neither builder infers a closed record from the declaration strings. If using one, narrow its returned values and construct the application record at the boundary. A type assertion alone would hide malformed input. [Typed result and parsing](commands.luau) · [Strict caller](cli.luau)

Representative output from the runs:

```text
Lua builder help     Usage: journal replay [--limit <limit>] <database>
Earlier wrapper help Usage: journal replay [-h] [--limit N] [DATABASE] ...
Luau builder help    probe journal replay [options] <database>
Luau builder error   error: option '--format' must be one of text, csv (got 'xml')
Luau callback error  error: --limit expects a positive integer
```

In the Rust tests, one caller-owned VM supplied output sinks, received both typed results, help and two recoverable errors, and then parsed successfully again. A second VM used the configured raw Lua builder and earlier wrapper with ambient printing disabled; both returned help, errors and a subsequent successful replay. The sample CLI writes recoverable errors to stderr and returns a tagged value. Fino exits 0 on that normal script return. The package's status 2 is also a return value, so the launcher or embedding host chooses how to present it. [Embedding checks](../../crates/fino/tests/argv_research.rs)

## Smallest next step for discussion

For one adopting tool, keep parsing beside its domain code. Instead of looking up a number in `argv` or `commandOptions` at each use, parse once and pass `args.limit` to replay. Accept `argv` explicitly and return help, diagnostics or typed options as data. File-summary and journal can share a package when their real CLI designs call for the same features. Generated help is the main benefit of the builder candidates. Before selecting a package, agree on duplicate options, `--`, help precedence and the host's exit-status policy. Defer completion, shell integration, code generation, and any Rust changes. The scope of this branch is the comparison.

### Placement and cost under the namespace criteria

Keep token interpretation in the adopting project. The two local grammars use 70 lines of Luau and need only the caller's argument list. Their cost is maintaining validation, usage text and tests in that project. The parser can run in a host with no capability grants. Presentation uses the existing injected I/O sinks. Neither the Fino binary nor unrelated scripts would acquire a dependency. [Worked question in #87](https://github.com/joshrotenberg/fino/pull/87) · [Probe](commands.luau)

For shared generated help, an opt-in pure Luau dependency would shift grammar maintenance to a package. Consumers would own version selection, licenses, imports and a small typed projection of dynamic results. The upstream Lua engine is 57,956 source bytes plus the earlier 5,362-byte adapter. The Lute battery is 5,760 bytes, and the pesde release archive is 27,372 bytes for a package with 16 Luau modules. These are input sizes; the spike did not measure executable-size or startup deltas. A default namespace would also commit every Fino host to a long-lived grammar, parser-error and packaging contract. The two examples supply no requirement for privileged OS access, native acceleration or a default installation. Revisit placement if real consumers establish a common grammar and the same CLI and embedding acceptance tests pass for the proposed package.

## Reproduce

Use macOS arm64 with the pinned Lune 0.11.2 and Lute 1.0.0 releases, Lua 5.5.1 and Python 3.12 or newer. Run from the repository root. The verifier checks the two downloaded source artifacts by SHA-256, stages them in a temporary directory, and runs fourteen cases for each of eight runtime/adapter combinations.

```sh
cargo build --locked -p fino
cargo test --locked -p fino --test argv_research --test project_tasks --test inline --test script
target/debug/fino check research/argv/cli.luau
target/debug/fino research/argv/cli.luau file-summary src -r --format csv
target/debug/fino research/argv/cli.luau journal replay review.db --limit 5

curl -fL 'https://registry.pesde.daimond113.com/v1/packages/4x8matrix%2Fcli_builder/0.2.1/luau/archive' -o /tmp/cli-builder.tgz
curl -fL 'https://raw.githubusercontent.com/luau-lang/lute/a4fbce2b78fe307878c2dfe594e753c33a574836/batteries/cli.luau' -o /tmp/lute-cli.luau
python3 research/argv/verify.py --fino target/debug/fino \
  --lune /path/to/lune --lute /path/to/lute --lua /path/to/lua \
  --cli-builder /tmp/cli-builder.tgz --lute-cli /tmp/lute-cli.luau
```
