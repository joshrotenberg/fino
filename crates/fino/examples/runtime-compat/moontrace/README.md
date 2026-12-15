# One Moontrace tile call

This opt-in [Rust example](../../embed_moontrace.rs) exercises the single
reply from [Fino #8](https://github.com/joshrotenberg/fino/issues/8#issuecomment-7705057750).
The fixture uses a synthetic pixel and needs no Moontrace source or assets.
It adds no public VM API, serializer, worker pool, threads or Lune shim.

Run from the checkout root with Cargo dependencies cached locally.

```sh
cargo run --quiet --locked --offline -p fino --example embed_moontrace
```

The example checks `caller.luau` and `worker.luau` with `fino::check_file`.
Both use the strict types in [contract.luau](contract.luau). Rust loads
each module in its own VM and gives the caller one function bound to the
child's `renderTile`. Only the named fields cross through Rust. The child
changes its copy of `width` to 0 while the caller still sees 1.

Rust checks the worker's full result list and counts calls. Luau packs the
host call directly to catch extra results, checks reply identity, compares
all 12 little-endian bytes for RGB (0.25, 0.5, 1), and checks both empty
strings and the nested counters. Success prints `one tile reply, 12 RGB bytes`.

To see strict checking reject a function that echoes the request, run this
separate check. Expect a nonzero exit because `Request` cannot replace `Reply`.

```sh
(
    cd crates/fino/examples/runtime-compat/moontrace &&
    cargo run --quiet --locked --offline -p fino --bin fino -- check -e '--!strict
local caller = require("./caller")
local contract = require("./contract")
caller.run(function(request: contract.Request): contract.Request return request end)'
)
```

## Optional Lute reference

Set `LUTE` to the absolute path of the extracted official macOS arm64
executable. Run from the checkout root. Only this entry uses `@lute/vm`.
It runs the same caller and worker and expects the same line of output.

```sh
(
    set -eu
    cd crates/fino/examples/runtime-compat/moontrace
    sha=b22a0d20776fcf82809eadd40f73a62c500651d497d0cd512df66d36b12e54af
    printf '%s  %s\n' "$sha" "$LUTE" | shasum -a 256 -c -
    test "$("$LUTE" --version)" = 1.0.1-nightly.20260424
    "$LUTE" check lute.luau caller.luau contract.luau worker.luau
    "$LUTE" run lute.luau
)
```
