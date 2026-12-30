# Documentation samples

`tests/docs.rs` reads `README.md` and every page in `docs/SUMMARY.md`. It runs the fenced blocks. `tests/docs_links.rs` checks the links. The blocks of one page run in order in one empty directory, as a reader would type them. Run the test through `cargo test`. It needs the path that Cargo puts in `CARGO`, and refuses to start without it. It also needs `ps`, to find the processes that a sample leaves. Shell variables carry over to the next block. `fino` is the binary under test, and [`cargo.luau`](cargo.luau) stands in for `cargo`.

```sh
cargo test --locked -p fino --features mcp,sqlite --test docs -- --nocapture
FINO_DOCS_PAGE=guide/files cargo test --locked -p fino --features mcp,sqlite --test docs
```

A block without a comment does the obvious thing: `luau` is type-checked and run, `sh` is run, and `json`, `jsonl` and `toml` are parsed. A comment above the fence, with only blank lines between them, changes that. It is invisible on GitHub and in the site.

| Comment | Meaning |
| --- | --- |
| `<!-- sample: file=NAME -->` | Save the block as NAME. Luau is type-checked and not run. |
| `<!-- sample: name=NAME -->` | Run a `luau` block under this file name, which error messages show. |
| `<!-- sample: check -->` | Only type-check the script. `check=1` expects the checker to reject it. |
| `<!-- sample: output -->` | The block is the standard output of the block that ran before it. In it, `...` stands for any text. |
| `<!-- sample: stderr -->` | The same for standard error. |
| `<!-- sample: fails=1 -->` | The script or the command exits with status 1. The block has one command, and an `output` or `stderr` block follows it. |
| `<!-- sample: args="a b" -->` | Arguments for a `luau` block. |
| `<!-- sample: mcp -->` | Pass `--mcp`. |
| `<!-- sample: wrap=ctx -->` | The fragment uses `ctx`. `wrap=scope` also gives it a task `scope`. |
| `<!-- sample: files="a.txt,b/" -->` | Create these files and directories first. |
| `<!-- sample: checkout -->` | Start at the root of a copy of the checkout. |
| `<!-- sample: same-directory -->` | Start where the last shell block ended. |
| `<!-- sample: background wait="TEXT" -->` | Leave the commands running and wait until they print TEXT. `capture="NAME:REGEX"` puts a match into a shell variable. |
| `<!-- sample: log -->` | The background commands print this text. |
| `<!-- sample: transcript -->` | A session at the prompt. The lines after `fino=>` are typed. |
| `<!-- sample: source=FILE -->` | A `rust` block whose lines are in FILE, which Cargo compiles. |
| `<!-- sample: skip="REASON" -->` | The block cannot run. At most 10% of all blocks may be skipped. |

`<!-- before` on its own line starts a comment whose other lines are added in front of the block, for set-up that the reader does not need to see. Error messages show the directory of the page as `/home/ada/demo`.

## What the test refuses

- A `~~~` fence, a fence in a quote or after a list marker, and `<pre>`. The test would not see such a sample.
- A shell command that fails without `fails`, also inside a pipeline.
- A `cargo` command with an argument, package, feature, target or profile that the workspace does not have.
- A sample that leaves a process running. Each command leads its own session. After the command, or after Ctrl-C for a background block, nothing in the session may be left. The test ends whatever it finds. A second process ends the samples when the test itself is interrupted.
