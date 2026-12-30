# Lint, fix, and preview Luau edits

`fino check --json` reports Luau's analyzer diagnostics. Lute 1.0.0 adds programmable lint rules, suggested fixes, and syntax-aware transforms. The verifier checks the Lute version and runs both binaries against temporary copies of one strict Luau script. The local run used the [pinned macOS arm64 Lute release](runtime-compatibility.md#release-pins). [Lute lint CLI](https://github.com/luau-lang/lute/blob/v1.0.0/docs/cli/lint/index.md) · [Lute transform CLI](https://github.com/luau-lang/lute/blob/v1.0.0/docs/cli/transform.md)

<!-- sample: skip="it needs Lute, a separate program" -->

```sh
python3 crates/fino/examples/lint-transform/verify.py \
  --fino ./target/debug/fino --lute /path/to/lute
```

## Lint locations and statuses

The two tools highlighted the same `unused` identifier after `"café🧪"` in the same source line.

| Tool | Rule and severity | Identifier range |
| --- | --- | --- |
| Fino | `LocalUnused`, warning | Line 4, columns 31–37, one-based Unicode scalar positions |
| Lute 1.0.0 | `unused_variable`, severity 2 | Line 3, offsets 34–40, zero-based UTF-8 byte positions |

Both range ends are exclusive. Convert Lute's byte offsets using the original line before rendering the range in an editor. Lute also offered a suggested edit for `parenthesized_conditions`. Running `lute lint --json --auto-fix fixed.luau` on a copy removed the redundant parentheses and kept the same output in Fino.

Lute 1.0.0 exited `0` when the configured severity of `unused_variable` was raised to error. A malformed file also returned `0`, with a plain-text parse error before the JSON on stdout. Fino reported that malformed file as a failure with status `1` and a valid JSON report. Use Fino's checker for a project check and inspect Lute's diagnostics separately when using its extra lint rules.

## Preview a transform

The migration replaces the string literal `"v1"` with `"v2"`. It leaves the same text in a comment and the longer literal `"v10"` intact. In this fixture the dry run reports progress, omits the replacement text, and leaves both paths untouched. Try it from the Fino checkout with both tools on PATH.

<!-- sample: skip="it needs Lute, a separate program" -->

```sh
fixture=crates/fino/examples/lint-transform
scratch=$(mktemp -d)
cp "$fixture/subject.luau" "$fixture/migrate-version.luau" "$scratch/"
(
  cd "$scratch" || exit 1
  cp subject.luau fixed.luau
  lute lint --json --auto-fix fixed.luau
  lute transform --dry-run --output candidate.luau migrate-version.luau fixed.luau
  lute transform --output candidate.luau migrate-version.luau fixed.luau
  fino check --json candidate.luau
)
```

Use a separate `--output` file to inspect the edit before applying it. The verifier compares its complete bytes with the expected edit, checks the candidate in Fino, and executes it to confirm the new output. These checks cover an external workflow on macOS arm64.

[Example and verifier](../crates/fino/examples/lint-transform) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
