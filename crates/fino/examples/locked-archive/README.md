# Offline restore fixture for Fino #12

This opt-in experiment uses Python 3.9+ on Unix and a prefilled, read-only
cache. Supply the raw gzip tar for `synpixel/base64` 3.0.1 (Luau) as a file
named `68964b29d06481f69008c2f67a9b7a7df9a27e8567cc4284f08edf16cd18d889`
directly under `CACHE`. The source identity and both SHA-256 pins are in
[verify.py](verify.py). Nothing is fetched on a miss.

From the repository root, with an existing Fino binary, run

```sh
CACHE=/absolute/path/to/recipe/cache
python3 -IB crates/fino/examples/locked-archive/verify.py "$CACHE" target/debug/fino
```

Omit the binary for the restore checks alone. The script copies
[reference-project](../reference-project) under `/tmp` and creates the recipe's
private request, lock and [alias map](../../../../docs/local-lua-dependencies.md)
there. With Fino, it checks all three entries, runs the two tests and runs
`report`. Its prerequisite decodes the sample through `require("codec")`
before the report prints `sample.txt: 2 lines`.

Both modes verify the fresh install and retry with a wrong member hash.
The original file must retain its identity and bytes. The temporary project
is removed on exit.

## Limits

Only this flat archive is in scope. The caps are 16 KiB compressed, 64 KiB
expanded and 16 KiB for `lib.luau`. The fixture trusts the pins, local
directories and single writer. Atomic replacement covers one file without
crash durability. Resolution, cache population, provenance checks and a
public lock format remain outside this experiment.
