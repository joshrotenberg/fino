# Fino runtime roadmap

Fino is a standalone Luau runtime and a single CLI for running, checking, testing, packaging, and shipping Luau tools. The baseline for its runtime scope is to cover the runtime libraries of both Lune and Lute. Fino also brings Bun's integrated workflows to Luau and adds opt-in namespaces for agent tools. The first day-to-day workloads are project automation, MCP tools, and agent sessions and independent reviews written in Luau.

Fino embeds upstream Luau, including its compiler and native codegen, through `mlua`. Its source inputs are plain Luau and Luau-compatible Lua. The same language powers the REPL, CLI, embedded Rust library, standard library, and bundled tools. [Existing runtime and examples](../README.md)

## Lune and Lute coverage

- **Lune** is a reference for standalone Luau scripts, async scheduling, filesystem and process APIs, networking, data formats, and single-binary use.
- **Lute** is a reference for portable `@std` modules, low-level `@lute` APIs, and developer tools such as checking, testing, debugging, and package management.
- **Bun** is the workflow reference for one installed command that manages a project, runs tasks and tests, watches changes, installs dependencies, and produces an executable. Fino applies those workflows to Luau.
- **Agent tools** extend those workflows with machine-readable diagnostics and schemas, tool discovery and serving, sessions and event streams, independent review, and isolated execution.

The milestone covers the runtime libraries of the pinned releases, including Lute's syntax and VM libraries. It also covers their globals, module resolution, supported embedding, CLI commands and flags, and executable build output. The starting references are Lune 0.11.2 and Lute 1.0.0.

Lune's Roblox asset tools, linting, source transforms and formatting are left out until a script needs one of them. Existing tools already work next to Fino for [lint and transforms](lint-transforms.md) and for [formatting](formatting.md).

Record new upstream releases and their capability changes before moving the reference pins. [Release pins and compatibility fixtures](runtime-compatibility.md) · [Lune API reference](https://lune-org.github.io/docs/api-reference/fs/) · [Lute standard library](https://lute.luau.org/std/) · [Lute CLI](https://lute.luau.org/cli/)

- **Inventory.** Record each capability in scope with its upstream entry point, Fino equivalent or open implementation issue, and the platforms where the pinned release offers it. Use one entry for shared functionality when the contracts agree, and separate fixtures where they differ.
- **Feature coverage.** Run each capability with Fino as the only Luau runtime installed. Link the Fino API or workflow, any dependency Fino ships to provide it, and any system prerequisites the upstream workflow also needs. Verify the relevant output, errors, and resource cleanup on the platforms where the pinned release offers the capability. Keep unverified platforms visible in the inventory.
- **Project migration.** For each upstream import or command, record whether existing code can use a compatibility adapter as written or needs a documented change to a Fino API. Keep `@fino/*` as the documented API for new projects. Where applicable, verify that compatibility imports resolve with the same declarations in the CLI, checker, and embedded Rust host. Match authored diagnostic locations between CLI and embedded checks. Run at least one existing project from each ecosystem that combines multiple upstream namespaces and an upstream CLI workflow, following the documented migration steps.

Track the milestone in [#8](https://github.com/joshrotenberg/fino/issues/8), with implementation in the relevant runtime and tooling epics. Public 0.1.0 keeps its existing plans for hosted qualification and distribution while coverage advances through the work queue. Use pinned Bun releases to qualify integrated project workflows. [Distribution epic #12](https://github.com/joshrotenberg/fino/issues/12) · [Bun toolkit](https://bun.com/docs) · [Bun executables](https://bun.sh/docs/compiler/executables)

The pinned compatibility inventory covers filesystem and path operations, subprocesses, the scheduler, and loopback HTTP behavior. The read-only Lune filesystem adapter exercises the shared provider and resolver contract. [Compatibility fixtures](runtime-compatibility.md) · [Namespace and grant contract](runtime-namespaces.md) · [Platform qualification](runtime-qualification.md)

Fino's first scheduler uses scope-owned Luau tasks and a host-provided clock. The same fixture runs with the CLI's monotonic clock and a fake clock that advances directly to each deadline. [Scoped tasks](task-scheduler.md)

Live Unix child handles use the same scheduler for stdin and output backpressure. The Rust scope owner settles and reaps children before the next scope starts. [Live child handles](live-child.md)

The Luau watch-and-rebuild example uses a scoped filesystem watcher and a fresh child scope per build. It streams output, handles timeout and Ctrl-C, and picks up edits queued during a build. [Watch and rebuild](watch-rebuild.md)

Fino's filesystem provider supports whole-file byte writes and typed metadata through the CLI and caller-owned Rust hosts. [Filesystem operations](filesystem-operations.md)

## Runtime contracts

- **Modules and types.** Give the runner, checker, REPL, embedded hosts, and bundles the same module identities, typed imports, and provider availability. Keep Luau checking modes and original source locations in both human-readable and structured diagnostics. Use the same pinned Luau version across execution and analysis.
- **Providers and resources.** Put OS operations, cancellation, and resource ownership in Rust providers. Keep pure library code in Luau where practical. Capability grants come from the host, and real, test, and replay providers use the same script-facing contracts. Keep process, network, tool, and session events streamable.
- **Analyzer.** Fino embeds upstream `Luau.Analysis` at the VM's pinned release and gives it the resolved module graph in memory. The checker maps reported positions back to authored source. The spike checks diagnostic parity and exit status against the matching standalone analyzer, with `luau-analyze` outside `PATH` for the embedded run. Keep analyzer size, startup and platform qualification in the runtime foundation epic. [Fino checker](../crates/fino/src/check.rs) · [Upstream analyzer build](https://github.com/luau-lang/luau/blob/0.748/CMakeLists.txt#L265)
- **Opt-in namespaces.** Keep ordinary scripting, I/O, data, and project tooling available through Fino's standard runtime. Add MCP, agent and model providers, Git/GitHub, session journals, and sandbox backends through explicit capabilities and optional dependencies. Use each namespace in a strict Luau example before treating it as a supported API.

## Active epics

| Epic | Acceptance milestone |
| --- | --- |
| [Luau runtime foundation and Lune/Lute compatibility](https://github.com/joshrotenberg/fino/issues/8) | Fino covers the runtime libraries of both pinned releases and can run representative projects from both ecosystems. |
| [Async runtime, shell, and system namespaces](https://github.com/joshrotenberg/fino/issues/9) | A watch-and-rebuild workflow streams a child process, cancels it cleanly, and can run again. |
| [Networking, web, and data namespaces](https://github.com/joshrotenberg/fino/issues/10) | A loopback client and server exchange a streaming response with a tested deadline and cleanup path. |
| [Bun-style project and developer tooling](https://github.com/joshrotenberg/fino/issues/11) | A clean checkout runs, checks, tests, and watches a Luau project through the installed runner. |
| [Packages, standalone builds, and releases](https://github.com/joshrotenberg/fino/issues/12) | A locked project restores and produces a standalone executable that runs away from its checkout. |
| [MCP transports, typed tools, and publishing](https://github.com/joshrotenberg/fino/issues/13) | One authored Luau tool is discovered, checked, and called over stdio and Streamable HTTP. |
| [Isolated execution and reusable environments](https://github.com/joshrotenberg/fino/issues/14) | A published tool runs in an offline pack with declared inputs and verified teardown. |
| [Agent namespaces and reference tools](https://github.com/joshrotenberg/fino/issues/15) | A resident agent session and an independent review run end to end as plain Luau projects. |

Keep one checklist per epic and use runnable examples to track coverage. The native CLI, embedded analyzer, task scopes, watch/test workflows, and both MCP transports are available today. A reference project should exercise the same resolver and provider contracts throughout.

The local REPL service reuses the interactive evaluator over private stdio pipes. [Wire protocol and nREPL comparison](local-repl.md)

The checker exposes structured diagnostic ranges through `fino check --json` and the Rust report API. [Checker diagnostics](check-diagnostics.md)

The file-summary project qualifies an external Luau formatter in check-only and write modes. [StyLua workflow and fixture](formatting.md)

The Lute lint and transform fixture compares diagnostic ranges with Fino and checks edits on a separate output file. [Lint, fixes, and transform workflow](lint-transforms.md)

The editor fixture resolves `@fino` modules in a real Luau LSP session and compares diagnostic locations with `fino check`. [Editor definitions](editor-definitions.md)

On macOS arm64, `fino debug --stdio` debugs the original line-count entry with its Fino providers. The session installs a pending breakpoint during import, stops to inspect a local, and resumes to the same output as the ordinary run. [Debugger workflow](debugger-workflow.md)

1. Use the published `.finomcp` artifact to qualify isolated execution with declared inputs, deadlines, cancellation, and repeatable teardown. [Execution provider contract](execution-providers.md) · [Isolation epic](https://github.com/joshrotenberg/fino/issues/14)
2. Build one resident session workflow and one independent review workflow in plain Luau. Use those applications to settle opt-in APIs for sessions, streaming, interruption, and durable tool results. [Agent tooling epic](https://github.com/joshrotenberg/fino/issues/15)
3. Keep broadening the Lune and Lute inventory through runnable compatibility fixtures. Pick API shims and module aliases where they help real projects migrate. Use Bun as the model for the combined run, check, test, watch, package, and build workflow. [Compatibility epic](https://github.com/joshrotenberg/fino/issues/8) · [Developer tooling epic](https://github.com/joshrotenberg/fino/issues/11)
4. Revisit locked dependency restoration, distribution, and the hosted platform matrix for public 0.1.0. Existing local source and bytecode builds cover standalone use during development. [Distribution epic](https://github.com/joshrotenberg/fino/issues/12)

## Agent tooling handoff

The [agent tooling specification](agent-tooling-spec.md) describes scope, ownership, and the next acceptance fixtures. [Umbrella epic #20](https://github.com/joshrotenberg/fino/issues/20) tracks this work across Fino and supporting projects. The playground entries below record local prototype results.

- **On main** at the start of this roadmap, Fino has file and process primitives, JSON and CSV, task manifests, source and bytecode standalone builds, Rust embedding, and opt-in MCP stdio client and serving. The typed wrapper generator supplies a Luau caller for file-summary. [Starting revision](https://github.com/joshrotenberg/fino/commit/201c24103f0832ede991e75ac3f26081f47acf8a) · [Typed wrapper example](guide/mcp.md#generate-a-typed-luau-wrapper)
- **Lunario** in the local `luau-playground/experiments/fino-agent` prototype exercised a real Claude session with live events, interruption, and a follow-up in the same session. The typed Luau fixture exercises those boundaries with an injected mock. [Agent provider contract and fixtures](agent-provider.md)
- **Tool publishing and isolation** in `luau-playground/experiments/fino-mcp` exercised discovery of a published tool and execution from a reusable offline Smol pack. The side chat verified that both callers discovered a tool and returned the same value as the host. An undeclared input produced a guest error. The verifier observed teardown after success, error, timeout, and disconnect. See the playground's `README.md` and `verify_code_smol.py` for the reproduction. Review the artifact contract and provider lifecycle in their epics before promoting the prototypes to main.

The MCP consumer evaluation records the keyword baseline, the local artifact metadata, and the replay against the offline provider. The isolation epic owns the handoff from the current artifact to an isolated guest. [MCP consumer evaluation](mcp-consumers.md) · [Epic #14](https://github.com/joshrotenberg/fino/issues/14)

## Reference applications

Use the provider fixtures to qualify session discovery, resident workers, streaming, interruption, and follow-up. The Fino PR reviewer exercises read-only review and structured result delivery against a pinned Git diff. [Agent provider fixtures](agent-provider.md) · [PR reviewer](agent-tooling-spec.md#run-an-independent-review) · [Saved session review delivery](review-checkpoints.md)

The Develop Fino with Fino milestone requires two real changes, one in the runtime and one in agent tooling, to go from issue to merge through Fino with independent review. [GitHub milestone](https://github.com/joshrotenberg/fino/milestone/1) · [Acceptance checklist](https://github.com/joshrotenberg/fino/issues/23)

The optional SQLite provider exercises bound parameters and transaction rollback from both the CLI and a host-supplied connection. [SQLite provider and fixture](sqlite.md)

## Language boundary

[Taro](https://github.com/joshrotenberg/taro) owns the Lisp compiler, its source-level tooling, and its language choices. Fino contains [an unedited release of the compiler](../vendor/taro/README.md), and compiles a `.taro` file when it loads one. The ordinary Luau runner, resolver, checker and bundler read the generated Luau, and messages name the Taro file. [Write a script in Taro](guide/taro.md) Changes to the language go to Taro. Fino takes them with a new release, and owns only the version of `@taro/script` that starts programs through the script context.

Fino began as a Fennel runtime on Lua 5.4. That prototype, with its tests, examples and guides, is kept at the tag [checkpoint/pre-luau](https://github.com/joshrotenberg/fino/tree/checkpoint/pre-luau). The last Fino tree with both source languages is on [archive/fino-lisp](https://github.com/joshrotenberg/fino/tree/archive/fino-lisp). The separate compiler branch is captured on [archive/fino-lisp-compiler](https://github.com/joshrotenberg/fino/tree/archive/fino-lisp-compiler). [Issue #16](https://github.com/joshrotenberg/fino/issues/16) records the compiler work. Fino's native REPL supports editing live values and source lookup. Any future native module reload work belongs with [developer tooling](https://github.com/joshrotenberg/fino/issues/11).

## Previous milestones

Issues #1–5 record the initial language, Luau, REPL, embedding, and scripting milestones. Remaining distribution work from [#6](https://github.com/joshrotenberg/fino/issues/6) continues in [Packages, standalone builds, and releases](https://github.com/joshrotenberg/fino/issues/12). The integrations from [#7](https://github.com/joshrotenberg/fino/issues/7) continue in the network, MCP, isolation, and agent epics.
