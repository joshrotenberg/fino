# Fino runtime roadmap

Fino is a standalone Luau runtime and a single CLI for running, checking, testing, packaging, and shipping Luau tools. The goal is to cover the general-purpose runtime capabilities of Lune and Lute, bring Bun's integrated workflows to Luau, and add opt-in namespaces for building agent tools. The first day-to-day workloads are project automation, MCP tools, and plain Luau implementations of Due and Seguimi.

Fino embeds upstream Luau, including its compiler and native codegen, through `mlua`. Plain `.luau` scripts are the entry point for new runtime milestones. Fino Lisp remains a supported frontend with its own development track and shares the module resolver, providers, VM, and diagnostics. [Existing runtime and examples](../README.md)

## What parity means

- **Lune** is a reference for standalone Luau scripts, async scheduling, filesystem and process APIs, networking, data formats, and single-binary use.
- **Lute** is a reference for portable `@std` modules, low-level `@lute` APIs, and developer tools such as checking, testing, linting, debugging, and package management.
- **Bun** is the workflow reference for one installed command that manages a project, runs tasks and tests, watches changes, installs dependencies, and produces an executable. Fino applies those workflows to Luau.
- **Agent tools** extend those workflows with machine-readable diagnostics and schemas, tool discovery and serving, sessions and event streams, independent review, and isolated execution.

Start with an inventory against pinned Lune, Lute, and Bun releases. For each public capability, record a reference example, the Fino equivalent or planned work, platform differences, and a reproducible check. Include specialized surfaces such as Lune's Roblox asset tools and Lute's syntax and VM tooling in that inventory. Use side-by-side fixtures to choose where a compatible import, reusable library, or small shim pays off. Keep `@fino/*` as Fino's documented API. [Lune API reference](https://lune-org.github.io/docs/api-reference/fs/) · [Lute standard library](https://lute.luau.org/std/) · [Lute CLI](https://lute.luau.org/cli/) · [Bun toolkit](https://bun.com/docs) · [Bun executables](https://bun.sh/docs/compiler/executables)

The pinned compatibility inventory covers filesystem, subprocess, scheduler and loopback HTTP behavior. The read-only Lune filesystem adapter exercises the shared provider and resolver contract. [Compatibility fixtures](runtime-compatibility.md) · [Namespace and grant contract](runtime-namespaces.md) · [Platform qualification](runtime-qualification.md)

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
| [Luau runtime foundation and Lune/Lute compatibility](https://github.com/joshrotenberg/fino/issues/8) | A strict Luau project uses the same imports and source diagnostics in the CLI, checker, and embedded Rust host. |
| [Async runtime, shell, and system namespaces](https://github.com/joshrotenberg/fino/issues/9) | A watch-and-rebuild workflow streams a child process, cancels it cleanly, and can run again. |
| [Networking, web, and data namespaces](https://github.com/joshrotenberg/fino/issues/10) | A loopback client and server exchange a streaming response with a tested deadline and cleanup path. |
| [Bun-style project and developer tooling](https://github.com/joshrotenberg/fino/issues/11) | A clean checkout runs, checks, tests, and watches a Luau project through the installed runner. |
| [Packages, standalone builds, and releases](https://github.com/joshrotenberg/fino/issues/12) | A locked project restores and produces a standalone executable that runs away from its checkout. |
| [MCP transports, typed tools, and publishing](https://github.com/joshrotenberg/fino/issues/13) | One authored Luau tool is discovered, checked, and called over stdio and Streamable HTTP. |
| [Isolated execution and reusable environments](https://github.com/joshrotenberg/fino/issues/14) | A published tool runs in an offline pack with declared inputs and verified teardown. |
| [Agent namespaces and Due/Seguimi reference tools](https://github.com/joshrotenberg/fino/issues/15) | A Due-style session and a Seguimi-style review run end to end as plain Luau projects. |

Keep one checklist per epic. Use the embedded-analyzer spike and compatibility inventory as the foundation, then a plain Luau project that watches a directory and owns a cancellable process. Build HTTP and project tests on that foundation. Carry the same examples into MCP Streamable HTTP, package restore, and standalone delivery as those capabilities land. The dependency links in the epics show where slices can proceed in parallel. [MCP transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

The first acceptance milestone is a clean project that checks, tests, and runs using one installed Fino runner. Grow it into a loopback service that serves an authored tool, then restore its locked dependencies and run its standalone executable away from the checkout. Qualify macOS arm64 first and track Linux x86-64 and Windows separately. Measure first and repeat launches separately.

## Agent tooling handoff

The playground entries record local prototype results. Integration and reproducible main-tree fixtures are tracked in the linked epics.

- **On main** at the start of this roadmap, Fino has file and process primitives, JSON and CSV, task manifests, source and bytecode standalone builds, Rust embedding, and opt-in MCP stdio client and serving. The typed wrapper generator calls file-summary and Due 0.2.1's `session_list`. [Starting revision](https://github.com/joshrotenberg/fino/commit/201c24103f0832ede991e75ac3f26081f47acf8a) · [Due session example](../README.md#list-due-sessions-over-mcp)
- **Lunario** in the local `luau-playground/experiments/fino-agent` prototype exercised a real Claude session with live events, interruption, and a follow-up in the same session. Carry the exact-run interruption and settlement behavior into the provider contract. Start integration with the existing typed MCP client and one scripted Due workflow.
- **Tool publishing and isolation** in `luau-playground/experiments/fino-mcp` exercised discovery of a published tool and execution from a reusable offline Smol pack. The side chat verified that both callers discovered a tool and returned the same value as the host. An undeclared input produced a guest error. The verifier observed teardown after success, error, timeout, and disconnect. See the playground's `README.md` and `verify_code_smol.py` for the reproduction. Review the artifact contract and provider lifecycle in their epics before promoting the prototypes to main.

The MCP consumer evaluation records the keyword baseline, the local artifact metadata, and the replay against the offline provider. The isolation epic owns the handoff from the current artifact to an isolated guest. [MCP consumer evaluation](mcp-consumers.md) · [Epic #14](https://github.com/joshrotenberg/fino/issues/14)

## Reference applications

Use [Due](https://github.com/joshrotenberg/due) to qualify session discovery, resident worker runs, event streaming, exact interruption, and follow-up. Use [Seguimi](https://github.com/joshrotenberg/seguimi) to qualify independent read-only review, result delivery, and state recovery. Validate each replacement workflow before switching that workflow over.

## Fino Lisp

[Fino Lisp language and compiler](https://github.com/joshrotenberg/fino/issues/16) is the dedicated language and compiler epic. Language design, macros, and self-hosting proceed in the dedicated Lisp session and epic. Sync changes through independently reviewed slices when they touch the shared VM, resolver, provider contracts, source maps, or bundle formats. Continue to exercise existing Lisp scripts through shared runtime regression tests.

The local `luau-playground/experiments/self-hosted-when` checkpoint starts from `77d5db8`. Fino-written `when` and `cond` run in one embedded Luau bytecode module while the Rust emitter uses the original source-spanned forms. In the playground's warm mixed-fixture comparison on Apple M4 Pro, borrowing reduced emission from 63.6 to 52.6 µs. The macro-free control moved from 47.8 to 48.6 µs. Emitted Luau and the checked diagnostics matched and 117 tests passed in that playground build. The next checkpoint compares cold and warm emission of a larger real script before deciding on a compiler change.

## Previous milestones

Issues #1–5 record the initial language, Luau, REPL, embedding, and scripting milestones. Remaining distribution work from [#6](https://github.com/joshrotenberg/fino/issues/6) continues in [Packages, standalone builds, and releases](https://github.com/joshrotenberg/fino/issues/12). The integrations from [#7](https://github.com/joshrotenberg/fino/issues/7) continue in the network, MCP, isolation, and agent epics.
