# CLI version identity

TR1 contract selected November 6, 2026, after reviewing src/main.rs parsing and
write_cli_output. The executable accepts `--version` during interpreter option
parsing and writes one line derived from Cargo package metadata.

```text
fino 0.1.0
```

The terminating newline is part of the output. Package version comes from
`CARGO_PKG_VERSION` at compilation. Copying the executable preserves its identity
independently of the caller cwd, source tree and Cargo installation. `--help`
lists the new flag.

## Parsing and precedence

Use the existing early-return help policy for both informational flags. The first
`--help`, `-h` or `--version` reached by option parsing supplies the response.
Already parsed valid options are retained only until that return. Earlier parse
errors return their ordinary failure before reaching later flags. Trailing tokens
are skipped after the informational response. This decision follows the current
left-to-right parser and help behavior.

| Invocation | Result |
| --- | --- |
| `fino --version` | Version line, status 0 |
| `fino --version --help` | Version line, status 0 |
| `fino --help --version` | Help, status 0 |
| `fino --unknown --version` | Unknown-option failure, status 1 |
| `fino --version --unknown` | Version line, status 0 |
| `fino --project MISSING --version` | Version line, status 0 |
| `fino --check --version` | Version line, status 0 |
| `fino --tasks --version` | Version line, status 0 |
| `fino script.fnl --version` | Script receives `--version` |
| `fino -e CODE --version` | Inline code receives `--version` |
| `fino - --version` | Stdin script receives `--version` |
| `fino --task NAME --version` | Task receives `--version` |
| `fino -- --version` | Executes a literal file named `--version` |

Option values remain literal. For example, `--init --version` names an init file,
and `--project --version` names a project path. Source and task boundaries stop
interpreter option parsing. A selected source can therefore receive informational
flag strings as ordinary argv. `--version` reached as an informational flag returns
before project selection, source collection, artifact validation, VM construction,
signal installation or startup evaluation. stdin stays available to the caller.

## Output ownership

Use write_cli_output for the line and its flush. A closed stdout reader is quiet
success. Other write or flush failures return status 1 with best-effort stderr.
This is the existing informational-output policy described in the local-running
guide. Embedding hosts own their own presentation and version reporting.

The package version describes the built Fino executable. Runtime libraries and
their pinned versions are documented in their respective guides. The contract
uses the existing binary CLI and Cargo metadata boundary.

## Verification

TR1 accepted November 6 after all 54 checks passed. The fresh 52-command roadmap
gate passed 176 Rust tests plus one rustdoc example, 39 PTY suites, eight probes
and strict Rust checks. Provenance reconstruction and copied release identity
also passed. The next selected increment is TR2 test-library qualification.

The version process/PTY suite exercises exact output, help precedence, earlier
parse failures, opaque values, every argument boundary, poisoned startup/projects,
unread stdin, unchanged output destinations, real terminal output, closed readers
and other output failures. A copied executable is checked outside the source tree.
TR1 acceptance requires the fresh complete roadmap gate and these new cases.
