# Luau runtime scoreboard

One command measures Fino against the other standalone Luau runtimes and writes a table: Lune, Lute, Zune and Seal as contenders, with Bun, Node.js, LuaJIT and the stock `luau` CLI as reference columns.

```sh
cargo build --locked --release -p fino --bin fino --features mcp,sqlite
python3 bench/scoreboard/scoreboard.py --fino main=target/release/fino --out scoreboard-out
```

The command downloads the runtimes pinned in [manifest.json](manifest.json), checks each archive against its SHA-256, runs every row for every runtime, and writes two files into `--out`:

- `results.json` holds every sample, the medians and spreads, the machine description, and the computed rankings.
- `index.html` is a self-contained page (inline CSS and script, no remote resources, light and dark) with the table, the leader of each row and Fino's distance from first.

It also prints the table as plain text. The exit status is non-zero when a present runtime fails a row and the failure is not listed under `expected_failures` in the manifest.

## Run it

You need Linux on x86-64, Python 3.10 or later (standard library only), [hyperfine](https://github.com/sharkdp/hyperfine), [wrk](https://github.com/wg/wrk), GNU `time` at `/usr/bin/time`, and `make` with a C compiler for LuaJIT. On Ubuntu 24.04: `sudo apt-get install hyperfine wrk time build-essential`.

| Command | What it does | Time on a 4-core machine |
| --- | --- | --- |
| `scoreboard.py --fino main=PATH --quick` | Smoke test: one short run per cell | about 7 minutes |
| `scoreboard.py --fino main=PATH` | The full run described below | about 2 hours (estimated from the smoke test; HTTP alone is about 55 minutes) |

- Pass `--fino LABEL=PATH` once per Fino build to compare. Each build gets its own column.
- `--only start,http,tasks,vm,json,io` selects row groups, and `--runtimes lune,zune` selects pinned runtimes.
- `--upstream-filter REGEX` runs a subset of the Luau benchmark suite.
- Results go to `--out` (default `bench/scoreboard/out`) and downloads are kept in `--cache` (default `bench/scoreboard/.cache`). Both defaults are ignored by Git. `--offline` uses the cache only.
- `--render results.json` rebuilds the page without measuring.
- `scoreboard.py --help` lists the run counts and durations you can override, such as `--http-seconds` and `--reps`.

Use a quiet machine for numbers you intend to quote. The page records the load average at the start and at the end of the run and says so when the machine was busy.

## How rows are defined

Each row has one program per runtime in `programs/<row>/`. The harness looks for `<runtime>.*` first, then for the shared file of the runtime's family: `luau.luau` for every Luau runtime, `js.js` or `js.mjs` for Bun and Node.js. Fino uses `fino.luau`, then `luau.luau`. A runtime with no program for a row shows `n/a`, and [programs/unsupported.json](programs/unsupported.json) gives the reason.

A program prints `key=value` tokens. The harness reads its metric from them and checks the answer first. A wrong answer, a crash or a missing token is a failure and never a time.

| Group | Rows | Measured | Checked |
| --- | --- | --- | --- |
| Start | hello script, peak memory, executable size | `hyperfine -N --warmup 20`, 200 runs in 10 interleaved rounds of 20; peak resident size from GNU `time` | standard output is exactly `Hello, World!` |
| HTTP | plaintext and JSON at 8, 64 and 1,024 connections | `wrk -t2 -d15s`, median of five runs, after a 2 s warm-up; requests per second, p50 and p99 latency | every response: status 200 and the exact body ([support/wrk_check.lua](support/wrk_check.lua)); headers before and after each run |
| Tasks | spawn 16,000 and 1,000,000 tasks that each yield twice | in-script wall time, 120 s limit | the count of finished tasks |
| VM | `fib(32)`, a 30,000,000-iteration loop, 10,000,000 `math.floor` calls, the Luau benchmark suite | in-script time | the numeric result |
| JSON | decode and encode `canada.json`, `citm_catalog.json`, `twitter.json` | MB of input per second, five passes per launch | the re-encoded document equals the input |
| Files and processes | write and read 100 MiB, list 10,000 files, spawn 200 processes | in-script time | size and SHA-256 of the file on disk, entry count, exit count |

- **HTTP** follows the plaintext and JSON serialization requirements of [TechEmpower FrameworkBenchmarks](https://github.com/TechEmpower/FrameworkBenchmarks) at commit `57d92fbec6f8fd7431bc77326dd0484e60c96e20`: the fixed body, `Content-Type`, `Server` and `Date` headers, `Content-Length` or `Transfer-Encoding`, and a JSON object built for each request. The load profile is the scoreboard's own: wrk without pipelining.
- **Tasks** use each runtime's zero-delay yield: `scope.wait()` in Fino, `task.wait()` in Lune, Lute and Zune, and an awaited `setImmediate` in Bun and Node.js.
- **JSON** documents come from [nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark) at a pinned commit and are fetched at run time. The comparison allows what Lua tables cannot express: an empty array may come back as an empty object, and an object member whose value is `null` may be dropped. Numbers must agree to 12 significant digits.
- **The Luau benchmark suite** is every program in `bench/tests`, `bench/micro_tests` and `bench/gc` of luau-lang/luau at tag 0.748 that imports `bench_support`, is not inside a resource directory, and runs to completion under the stock `luau` CLI. The row is the geometric mean of the per-benchmark medians, over the benchmarks that every Luau runtime completed. The page lists every benchmark and every program a runtime failed. Three mechanical changes are applied to the staged copies for all runtimes alike: files are staged as `.luau`, the `script and require(script.Parent.bench_support) or …` import becomes a plain relative `require`, and `bench_support` is the scoreboard's stand-in ([support/bench_support.luau](support/bench_support.luau)) so the harness controls the run count.

## Statistics

- Within a row the runtimes take turns. Every repetition runs each runtime once before the next repetition starts, and the starting runtime rotates.
- A cell is the median of its samples. Its spread is the interquartile range, or the full range below four samples.
- The leader of a row is the best median among Fino and the contenders. Reference columns are compared with the leader and cannot lead.
- `vs_first` is how many times worse than the leader a cell is. `within_5pct` is `vs_first <= 1.05`.
- Two cells are within noise of each other when their spreads overlap. A row is marked within noise when the leader's spread overlaps another contender's.
- `results.json` records the CPU model, core count, kernel, memory and load averages.

All of this is computed in `scoreboard.py` and stored in `results.json`. The page only displays it.

## The held-back rule

Some upstream bench files are reserved for a separate checker. A file is held back when the first byte of `sha256("fino-held-back-v1:" + path)` is below `0x33`, where `path` is relative to the luau repository root, in the form `bench/tests/base64.lua`.

The fetch step applies the rule to member names while it streams the source archive. A held-back file is never written to disk, and the archive is deleted as soon as the other files are out. The scoreboard reports only how many files were held back. A program that needs a held-back module does not run standalone and is left out.

Do not unpack the luau source archive by other means when working on the scoreboard.

## Add a runtime

1. Add an entry under `runtimes` in [manifest.json](manifest.json) with the release asset URL, the archive kind (`zip` or `tar`), the path of the binary inside it, the command template and `role` (`contender` or `reference`). Set `sha256` from the publisher's checksum file. If there is none, run the scoreboard once: the mismatch message prints the digest of the download.
2. Add `programs/<row>/<runtime>.luau` for each row the runtime can do. Rows that are pure Luau already work through `luau.luau`.
3. Record what it cannot do in `programs/unsupported.json`.
4. Run `scoreboard.py --quick --runtimes <runtime>` and fix what fails. A failure that belongs to the runtime goes under `expected_failures` with its reason.

To mark a pinned runtime as unobtainable, replace its `asset` with `"unavailable": "the reason"`. A download or build that fails at run time is recorded the same way in `results.json`, and the scoreboard carries on with the runtimes it has.

## Known limits

- The numbers describe one machine. Client and server share it in the HTTP rows, so wrk's two threads compete with the server for cores.
- Each runtime runs with its default settings. Lune, Zune and Seal compile hot functions to native code by default; the stock `luau` CLI does so only in the `luau --codegen` column.
- The runtimes embed different Luau versions (the page lists them), so the suite compares runtimes as shipped, not one VM under different hosts.
- In-script timers exclude process start, which has its own row.
- LuaJIT is built from source with `make`, so its numbers depend on the local compiler.
- The executable-size row counts only the main binary. Zune also ships its standard library as Luau source next to the binary.
- The nightly workflow in `.github/workflows/scoreboard.yml` has not been run yet. Hosted runners are shared machines and will produce noisier numbers than a dedicated one.
