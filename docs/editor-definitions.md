# Luau editor definitions for Fino

The Luau language server can resolve `@fino` modules from the same source files that Fino embeds for checking. Use the `crates/fino/stdlib` directory from the checkout that matches your runner. Point the `fino` alias at it, or copy the files into a new project-local `definitions` directory. Add the alias to the project's existing `.luaurc`.

```json
{
  "aliases": {
    "fino": "./definitions"
  }
}
```

Use the standard platform and enable Luau's new solver. With the older solver, `luau-lsp analyze` reports errors on the `read` fields in Fino's type declarations. In the VS Code extension these settings are `luau-lsp.platform.type` set to `standard` and `luau-lsp.fflags.enableNewSolver` set to `true`. For a stdio client, put `{"luau-lsp.platform.type":"standard"}` in `lsp-settings.json` and start the server as follows. [Luau LSP client configuration](https://github.com/JohnnyMorganz/luau-lsp/blob/1.70.1/editors/README.md) · [VS Code extension settings](https://github.com/JohnnyMorganz/luau-lsp/blob/1.70.1/editors/code/package.json)

<!-- sample: skip="it needs luau-lsp, a separate program" -->

```sh
luau-lsp lsp --stdio --settings lsp-settings.json --flag LuauSolverV2=true
```

## Verified on macOS arm64

In a stdio LSP session, definition requests resolved `path.join` to its export in `path.luau` and `json.encode` to its export in Fino's static `json.luau` signatures. Changing the last path argument to `42` produced the same range from the language server and `fino check`, starting on line 8, column 39. Adding a shebang moved both diagnostics to line 9 and kept definition lookup working.

With the new solver enabled, `luau-lsp analyze` accepted the marker script and rejected the shebang. The server's stdio workflow accepted both, as did `fino check` for both valid scripts. Keep `fino check` as the project check. Fino resolves built-ins through its own registry, and editor aliases do not grant optional runtime capabilities.

The verifier uses temporary source copies and checks the language server's version. The run used the official `luau-lsp-macos.zip` for 1.70.1, verified against SHA-256 `7d3936e8dec6dc77547abd061d2e950da392562a5f94858b880f23dba50d84cd`. [Pinned luau-lsp release](https://github.com/JohnnyMorganz/luau-lsp/releases/tag/1.70.1)

<!-- sample: skip="it needs luau-lsp, a separate program" -->

```sh
python3 crates/fino/examples/editor-definitions/verify.py \
  --fino ./target/debug/fino --luau-lsp /path/to/luau-lsp
```

[Fixture](../crates/fino/examples/editor-definitions) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
