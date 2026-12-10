# MCP tool search and isolated execution

The local MCP artifact supplies a tool name, description, input and output schemas, declared capabilities, and an inventory of bundled modules. `fino --mcp mcp inspect` exposes that metadata directly from the manifest. The file-summary artifact was copied to an empty workspace, granted a local input directory, and called over stdio and Streamable HTTP. [Artifact commands](../README.md#publish-a-local-tool-artifact) · [Relocation tests](../crates/fino/tests/mcp_publish.rs)

## Search by description

This section records the mixed-language playground before the Luau-only pivot. The playground search ranks distinct matching terms from the tool name, description, and exported binding. It returned the typed file-summary binding from an empty workspace. The Luau and Fino Lisp callers used that binding, returned the same word count, and ran as saved CLI scripts against a second input.

The table records three separate calls to the same MCP `search` tool. Pass the displayed text as the `query` argument.

| Query | Matches |
| --- | ---: |
| `count bytes words lines` | 1 |
| `tally terms` | 0 |
| `resize photos` | 0 |

This gives a repeatable keyword baseline and a synonym miss for future semantic ranking. A catalog can use the artifact manifest as its descriptor. A caller can then discover the available tool over MCP and generate a wrapper from the advertised schemas. Evaluate ranking on representative catalogs and paraphrased requests before choosing an index or embedding model.

## Run through an offline provider

The playground's Smol probe discovered a published word-count binding and ran it through the host worker and a prepared offline guest. The Luau and Fino Lisp callers both returned the value `4`, stdout `"4\n"`, empty stderr, and exit status `0`. The verifier observed each guest with networking disabled and confirmed that the engine removed it. It also checked a missing staged input, path traversal and symlink rejection, separate stdout and stderr, and a module invocation that returned a value alongside exit status `23`.

The lifecycle probe submitted three simultaneous calls. It admitted two and reported the third as busy. Both machines were absent from the engine inventory when the replies had arrived. The deadline returned in 30.3 seconds and the same server accepted another call. Closing MCP stdin during a run removed the observed machine and its storage directory.

The guest used SmolVM 1.37.5 on macOS arm64 with the existing `fino-runtime.smolmachine` pack. Its SHA-256 remained `294f763ef1e5d9e5da0ea16ab6ecbe8148be0ec89c9ab8340eaabdebb876c7a8` across the lifecycle probe.

This earlier probe exercised the playground's published source modules. The current replay publishes a plain Luau `.finomcp` artifact and compares the same discovery and call through the local runner and an offline guest. [Execution provider contract and verifier](execution-providers.md#published-tool-replay) · [Isolation epic #14](https://github.com/joshrotenberg/fino/issues/14)

From the playground checkout's `experiments/fino-mcp` directory, use its existing host binary, prepared pack, and matching engine.

```sh
smol_engine=$(command -v smolvm)
pack=target/smol-images/fino-runtime.smolmachine
python3 -B verify_search.py
python3 -B verify_code_smol.py --pack "$pack" --engine "$smol_engine"
fino_pack_before=$(shasum -a 256 "$pack")
python3 -B verify_sandbox_lifecycle.py --pack "$pack" --engine "$smol_engine"
test "$fino_pack_before" = "$(shasum -a 256 "$pack")"
```
