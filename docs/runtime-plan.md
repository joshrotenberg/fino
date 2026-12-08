# Fino runtime plan

Fino is a runtime for project automation and scripting with two core source forms. Plain Luau `.luau` files use the Luau language directly. Fino Lisp `.clj` files compile to Luau and add Clojure-inspired syntax and macros. Both use the same Luau VM, typed `@fino/*` modules, and Rust host providers. Programs can mix the two forms through ordinary imports.

## Shared contracts

- **Modules and tooling.** Give both source forms the same resolver, type checking, runtime diagnostics, command-line argument handling, and source and bytecode bundles. Preserve authored source locations and handwritten Luau checking modes. The Lisp compiler lowers language features into ordinary Luau values and calls.
- **Host services.** Expose the same typed filesystem, paths, process, environment, streams, and data-format APIs to both source forms. Rust owns the OS operations and resource lifetimes. The caller can supply providers for real execution, tests, or replay.
- **Tasks.** Use named task functions that take the shared host context and arguments. A project manifest can declare names, dependencies, descriptions, and entry files. Listing and planning can read the manifest directly. Task bodies use either language.
- **Embedding and distribution.** Support a caller-owned `mlua` VM and prebuilt runners. Keep codegen and cancellation under host control. Qualify process cleanup and standalone packaging on each supported platform.

## Work in order

1. Run the Git report as a Lisp entry and a strict Luau entry against the same typed process API. Exercise both with named tasks, real and replay providers, cancellation, and relocated bundles.
2. Add a plain Luau script entry for idiomatic top-level scripts alongside modules that export `main` and named tasks. Specify argument and host-service access for that entry.
3. Add project task discovery and dependency planning. Use a small data manifest and exercise a project that calls both Luau and Lisp task functions.
4. Expand the common toolkit around real workflows. Cover filesystem and path utilities, process streaming and deadlines, and common data formats. Compare Lune and Lute components where reuse fits the host contract. Keep agent integrations opt-in.

The [toolkit and tasks epic](https://github.com/joshrotenberg/fino/issues/5) tracks the runtime and project-task work. The [distribution epic](https://github.com/joshrotenberg/fino/issues/6) tracks runner qualification and release artifacts.

## Reference applications

Use Fino implementations of Due and Seguimi as reference applications. Start with workflows that run directly through the Fino binary, including inline experiments and saved scripts in either language. Use those applications to drive the integration work in the [optional extensions epic](https://github.com/joshrotenberg/fino/issues/7).

The first opt-in integration is the [MCP stdio client](../README.md#discover-and-call-mcp-tools-over-stdio). Both languages check the same import and call the same file-summary tool through the CLI or an embedded Rust VM.

The remaining platform qualification and prebuilt release work in the distribution epic is deferred. Standalone packaging is available for workflows that need it.
