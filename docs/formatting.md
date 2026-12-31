# Check Luau formatting with StyLua

Use the pinned StyLua CLI alongside `fino check`. The formatter checks layout and verifies the formatted syntax tree. Fino checks types and resolves project imports.

Put the formatter settings in a `stylua.toml` at the project root. The fixture uses these settings.

```toml
syntax = "Luau"
indent_type = "Spaces"
indent_width = 4
```

From the project root, run this with StyLua 2.6.0 installed.

<!-- sample: skip="it needs StyLua, a separate program" -->

```sh
stylua --config-path stylua.toml --no-editorconfig --verify --check --output-format unified .
```

| Unified check status | Meaning |
| --- | --- |
| `0` | All selected files are already formatted. |
| `1` | Files need formatting. The command prints a diff and preserves the files. |
| `2` | At least one file failed to process, for example because it could not be parsed. |

Omit `--check --output-format unified` to write formatting changes. Prefer unified output for an exit-status check. StyLua 2.6.0's JSON mode emits formatting differences on stdout and parse diagnostics on stderr. A malformed file by itself emitted JSON parse errors and exited `0`, so a JSON consumer needs to read stderr as well as check the exit status.

## Verified on macOS arm64

The local verifier runs StyLua against temporary copies of Fino's file-summary example with intentional spacing changes. Check-only mode leaves the bytes intact. Write mode preserves the shebang, strict checking directives, and Fino script marker. Fino type-checks the entry and its imports and prints the same report before and after formatting. A second formatting check passes. The verifier also exercises malformed input in unified and JSON modes.

The local run verified the official `stylua-macos-aarch64.zip` against SHA-256 `dab9b66d340ca5ffc8225211f1dcf89b84783e09b8cbec8c518497eba81f3c42`. Unpack that release or use the corresponding binary for your platform. The verifier checks the binary's version. Run it from the Fino checkout with the installed runner or a local build. [StyLua v2.6.0 assets](https://github.com/JohnnyMorganz/StyLua/releases/tag/v2.6.0)

<!-- sample: skip="it needs StyLua, a separate program" -->

```sh
python3 crates/fino/examples/file-summary/verify-format.py \
  --fino ./target/debug/fino --stylua /path/to/stylua
```

The pinned Lute 1.0.0 CLI exposes `lint` and `transform`. Its formatter is under development. Keep StyLua as an external project tool for this workflow. Editor integration is tracked separately in the tooling epic. Lint fixes and transforms are [out of scope](runtime-plan.md#lune-and-lute-coverage) for now. [Lute 1.0.0 CLI](https://github.com/luau-lang/lute/blob/v1.0.0/docs/cli/index.md) · [Lute formatter development](https://github.com/luau-lang/lute/pull/1078) · [Fino issue #11](https://github.com/joshrotenberg/fino/issues/11)
