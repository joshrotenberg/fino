# Luau runtime scoreboard

One command measures Fino against the other standalone Luau runtimes and writes a table: Lune, Lute, Zune and Seal as contenders, with Bun, Node.js, LuaJIT and the stock `luau` CLI as reference columns.

```sh
cargo build --locked --release -p fino --bin fino --features mcp,sqlite
python3 bench/scoreboard/scoreboard.py --fino main=target/release/fino --out scoreboard-out
```

The command downloads the runtimes pinned in [manifest.json](manifest.json), checks each archive against its SHA-256, runs every row for every runtime, and writes two files into `--out`:

- `results.json` holds every sample, the medians and spreads, the machine description, and the computed rankings.
- `index.html` is a self-contained page (inline CSS and script, no remote resources, light and dark) with the table, the leader of each row and Fino's distance from first.

It also prints the table as plain text. The exit status is 1 when a runtime fails or times out on any row or on any program of the Luau benchmark suite, unless `expected_failures` in the manifest lists that failure for a pinned runtime. A Fino build under test is never excused. [Failures and timeouts](#failures-and-timeouts) has the rules.

## Run it

You need Linux on x86-64, Python 3.10 or later (standard library only), [hyperfine](https://github.com/sharkdp/hyperfine), [wrk](https://github.com/wg/wrk), GNU `time` at `/usr/bin/time`, and `make` with a C compiler for LuaJIT. On Ubuntu 24.04: `sudo apt-get install hyperfine wrk time build-essential`.

| Command | What it does | Time on a 4-core machine |
| --- | --- | --- |
| `scoreboard.py --fino main=PATH --quick` | Smoke test: one short run per cell | about 9.5 minutes with Fino at f9ac92e; 3 of them are the tasks rows, where Fino takes about 50 s for 16,000 tasks and runs into the 120 s limit at 1,000,000 |
| `scoreboard.py --fino main=PATH` | The full run described below | about 2 hours (estimated from the smoke test; HTTP alone is about 55 minutes) |

- Pass `--fino LABEL=PATH` once per Fino build to compare. Each build gets its own column.
- A Fino binary must stay the same file for the whole run. The command exits with status 1 when one changed meanwhile, for example because a build replaced it.
- `--baseline LABEL` names one of those columns as a reference build that is not under test, such as the commit a branch started from. Only that column gets the known failures the manifest lists for `baseline-fino`. Without the option every Fino column is under test.
- `--only start,http,tasks,vm,json,io` selects row groups, and `--runtimes lune,zune` selects pinned runtimes.
- `--upstream-filter REGEX` runs a subset of the Luau benchmark suite.
- Results go to `--out` (default `bench/scoreboard/out`) and downloads are kept in `--cache` (default `bench/scoreboard/.cache`). Both defaults are ignored by Git. `--offline` uses the cache only. Use a cache directory from one run at a time.
- `--render results.json` rebuilds the page without measuring.
- `scoreboard.py --help` lists the run counts and durations you can override, such as `--http-seconds` and `--reps`.

Use a quiet machine for numbers you intend to quote. The scoreboard watches the machine around every measurement, for the whole run:

- It samples the 1-minute load average before and after each measurement and records the highest value, for the run and for each cell.
- It takes the CPU time of the whole machine during each measurement from `/proc/stat` and subtracts the CPU time of the processes it measured. The rest is what other processes used, and it is added up per cell.
- A cell is marked `busy machine` when other processes used more than a quarter of the machine's cores while it was measured, which is 1 core of 4. Cells measured for less than 0.2 s in total are not judged.
- The page has a `Busy machine` banner when any cell is marked, or when the load average went above the number of cores. The benchmarks alone do not cause that: the busiest row is HTTP, with the server and wrk's two threads.

The ranking, the suite rules, the expected-failure matching, the exit status, the page and the fetch filter have self-tests that need no runtime and no network:

```sh
python3 -m unittest discover -s bench/scoreboard
```

## How rows are defined

Each row has one program per runtime in `programs/<row>/`. The harness looks for `<runtime>.*` first, then for the shared file of the runtime's family: `luau.luau` for every Luau runtime, `js.js` or `js.mjs` for Bun and Node.js. Fino uses `fino.luau`, then `luau.luau`. A runtime with no program for a row shows `n/a`, and [programs/unsupported.json](programs/unsupported.json) gives the reason.

A program prints `key=value` tokens. The harness reads its metric from them and checks the answer first. A wrong answer, a crash or a missing token is a failure and never a time.

| Group | Rows | Measured | Checked |
| --- | --- | --- | --- |
| Start | hello script, peak memory, executable size | 200 timed starts per runtime, from ten `hyperfine -N --warmup 20 --runs 20` invocations; peak resident size from GNU `time` | standard output is exactly `Hello, World!` |
| HTTP | plaintext and JSON at 8, 64 and 1,024 connections | `wrk -t2 -d15s`, median of five runs, after a 2 s warm-up; requests per second, p50 and p99 latency, socket errors | every response: status 200 and the exact body ([support/wrk_check.lua](support/wrk_check.lua)); headers before and after each run |
| Tasks | spawn 16,000 and 1,000,000 tasks that each yield twice | in-script wall time, 120 s limit | the count of finished tasks |
| VM | `fib(32)`, a 30,000,000-iteration loop, 10,000,000 `math.floor` calls, the Luau benchmark suite | in-script time | the numeric result |
| JSON | decode and encode `canada.json`, `citm_catalog.json`, `twitter.json` | MB of input per second, five passes per launch | the re-encoded document equals the input |
| Files and processes | write and read 100 MiB, list 10,000 files, spawn 200 processes | in-script time | size and SHA-256 of the file on disk, entry count, exit count |

- **Start** does not run one `hyperfine --runs 200` per runtime. Ten rounds go through the runtimes in turn, and each round gives a runtime one `hyperfine -N --warmup 20 --runs 20`. The 200 times are pooled into one median. A runtime's starts are therefore spread over the whole measurement, and each round begins with its own 20 warm-up starts.
- **HTTP** follows the plaintext and JSON serialization requirements of [TechEmpower FrameworkBenchmarks](https://github.com/TechEmpower/FrameworkBenchmarks) at commit `57d92fbec6f8fd7431bc77326dd0484e60c96e20`: the fixed body, `Content-Type`, `Server` and `Date` headers, `Content-Length` or `Transfer-Encoding`, and a JSON object built for each request. The load profile is the scoreboard's own: wrk without pipelining. Every cell shows its socket errors (failed connects, reads and writes, and timeouts) as a share of the requests, pooled over all runs of the cell. The cell is judged once, on that pooled share, so no single run decides and the order of the runs does not matter. Up to 1%, the cell is ranked. Above 1%, the cell keeps its throughput, greyed, and is not ranked. That costs a pinned runtime its place on the row and nothing else. For a Fino column it also makes the command exit with status 1.
- **Tasks** spawn tasks that each yield to the scheduler twice. The time runs from before the first spawn until the last task finishes. Each runtime uses the fastest yield it offers that lets all the other tasks run. [The tasks yield](#the-tasks-yield) has the candidates and their times.
- **JSON** documents come from [nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark) at a pinned commit and are fetched at run time. The comparison allows what Lua tables cannot express: an empty array may come back as an empty object, and an object member whose value is `null` may be dropped. Numbers must agree to 12 significant digits.

### The tasks yield

Runtimes spell "let the other tasks run, then continue" differently, and the spellings do not cost the same. [programs/tasks/yields.json](programs/tasks/yields.json) lists every candidate for each runtime and names the one the scoreboard uses. Each tasks program implements all of its candidates and takes the name as its second argument. [yield_candidates.py](yield_candidates.py) decides between them:

1. Three traced tasks must run all three first steps, then all three second steps, then all three third steps: `a1 a2 a3 b1 b2 b3 c1 c2 c3`. Each task then yielded exactly twice, and each yield let both other tasks run. A candidate that does not do that is out. The scoreboard repeats this check for the chosen yield before it times a row, and the row fails if the check does.
2. The remaining candidates are timed in turn at 16,000 and at 1,000,000 tasks. A candidate is judged by its best time over the launches, which other load on the machine disturbs least.
3. The fastest candidate at 16,000 tasks wins. Among candidates within 5% of it, the fastest at 1,000,000 tasks wins.

The measurement that the choices rest on, with `--runs 15 --large-runs 5` on a 4-core machine. Other jobs kept its 1-minute load average between 11 and 13 meanwhile, which is why the best time is the one to read. A candidate that takes over five seconds is launched once.

| Runtime | Yield | Code | Three traced tasks | 16,000 tasks: best (median) | 1,000,000 tasks: best (median) |
| --- | --- | --- | --- | --- | --- |
| Lune | `wait` **(chosen)** | `task.wait()` | interleave | 93.1 ms (114.7 ms) | fails |
| Lune | `wait0` | `task.wait(0)` | interleave | 95.0 ms (118.4 ms) | fails |
| Lune | `defer_spawn` | `task.defer(task.spawn, coroutine.running()) coroutine.yield()` | interleave | 112.5 ms (144.9 ms) | timeout |
| Lune | `defer_resume` | `task.defer(coroutine.resume, coroutine.running()) coroutine.yield()` | interleave | 114.2 ms (142.6 ms) | timeout |
| Lune | `defer_self` | `task.defer(coroutine.running()) coroutine.yield()` | never resumes | | |
| Lute | `wait` | `task.wait()` | interleave | 39.7 ms (59.3 ms) | 4.37 s (4.53 s) |
| Lute | `wait0` | `task.wait(0)` | interleave | 39.5 ms (51.5 ms) | 5.16 s (1 run) |
| Lute | `defer_self` **(chosen)** | `task.defer(coroutine.running()) coroutine.yield()` | interleave | 19.8 ms (30.7 ms) | 2.08 s (2.60 s) |
| Lute | `deferSelf` | `task.deferSelf()` | interleave | 20.8 ms (32.9 ms) | 2.40 s (2.54 s) |
| Zune | `wait` | `task.wait()` | interleave | 21.1 ms (29.7 ms) | 1.54 s (1.59 s) |
| Zune | `wait0` | `task.wait(0)` | interleave | 23.2 ms (38.6 ms) | 1.61 s (1.69 s) |
| Zune | `defer_self` **(chosen)** | `task.defer(coroutine.running()) coroutine.yield()` | interleave | 19.9 ms (29.8 ms) | 1.48 s (1.51 s) |
| Zune | `delay0` | `task.delay(0, coroutine.running()) coroutine.yield()` | interleave | 22.5 ms (34.2 ms) | 1.72 s (1.77 s) |
| Bun | `microtask` | `await null` | interleave; excluded (microtask queue: no turn of the event loop) | 9.9 ms (22.6 ms) | 457.5 ms (605.8 ms) |
| Bun | `immediate` **(chosen)** | `await new Promise((resolve) => setImmediate(resolve))` | interleave | 34.5 ms (62.1 ms) | 1.75 s (1.85 s) |
| Bun | `timeout0` | `await new Promise((resolve) => setTimeout(resolve, 0))` | interleave | 46.5 ms (81.4 ms) | 2.31 s (2.72 s) |
| Bun | `next_tick` | `await new Promise((resolve) => process.nextTick(resolve))` | interleave; excluded (nextTick queue: no turn of the event loop) | 64.6 ms (79.5 ms) | 1.63 s (1.97 s) |
| Bun | `scheduler_yield` | `await scheduler.yield()` | interleave | 81.9 ms (106.2 ms) | 3.07 s (3.65 s) |
| Node.js | `microtask` | `await null` | interleave; excluded (microtask queue: no turn of the event loop) | 25.0 ms (38.8 ms) | 2.12 s (2.21 s) |
| Node.js | `immediate` **(chosen)** | `await new Promise((resolve) => setImmediate(resolve))` | interleave | 66.3 ms (108.7 ms) | 5.42 s (1 run) |
| Node.js | `timeout0` | `await new Promise((resolve) => setTimeout(resolve, 0))` | interleave | 112.0 ms (136.6 ms) | 5.51 s (1 run) |
| Node.js | `next_tick` | `await new Promise((resolve) => process.nextTick(resolve))` | interleave; excluded (nextTick queue: no turn of the event loop) | 87.0 ms (117.0 ms) | 3.48 s (3.98 s) |
| Node.js | `scheduler_yield` | `await scheduler.yield()` | interleave | 89.4 ms (142.9 ms) | 6.30 s (1 run) |

- **Lute and Zune** are level at 16,000 tasks when both use the same idiom, 19.8 ms and 19.9 ms. Lute's `task.wait()` goes through the scheduler too and costs twice as much.
- **Lune** has no zero-delay yield that beats `task.wait()`, which sleeps about 1 ms: `task.defer` does not resume the thread that calls it, and the two ways around that are slower. The scoreboard uses `task.wait()`, and Lune's tasks cells say that it is not a zero-delay yield.
- **Bun and Node.js** are reference columns. `await null` and `process.nextTick` continue from a queue that is drained before control returns to the event loop, so no other work of the runtime gets a turn. They are measured and cannot be chosen. `setImmediate` is one turn of the event loop.

Fino at f9ac92e takes about a minute for 16,000 tasks and does not finish 1,000,000, so its two candidates were measured with `--counts 2000,16000 --runs 7 --large-runs 1`, on main (f9ac92e) and on a faster build:

| Runtime | Yield | Code | Three traced tasks | 2,000 tasks: best (median) | 16,000 tasks: best (median) |
| --- | --- | --- | --- | --- | --- |
| Fino (main) | `wait` **(chosen)** | `scope.wait()` | interleave | 245.6 ms (316.7 ms) | 51.57 s (1 run) |
| Fino (main) | `wait0` | `scope.wait(0)` | interleave | 280.4 ms (351.2 ms) | 50.17 s (1 run) |
| Fino (candidate) | `wait` **(chosen)** | `scope.wait()` | interleave | 81.9 ms (99.4 ms) | 17.73 s (1 run) |
| Fino (candidate) | `wait0` | `scope.wait(0)` | interleave | 98.5 ms (104.7 ms) | 18.29 s (1 run) |

`scope.wait()` is the yield that [docs/task-scheduler.md](../../docs/task-scheduler.md) documents: "An omitted duration queues the continuation for the next turn." `scope.wait(0)` is the same call with the default written out. The program uses nothing but `@fino/task`.

```sh
python3 bench/scoreboard/yield_candidates.py --fino main=target/release/fino
```

The command prints this table for your machine and exits with status 1 when a `chosen` entry is not the winner, or within 5% of the winner at both sizes. A size at which either of the two has fewer than three launches does not count against the choice. To dispute a choice, add the yield you have in mind to the runtime's tasks program and to `yields.json`, and run the command.

### The Luau benchmark suite

The suite is every program in `bench/tests`, `bench/micro_tests` and `bench/gc` of luau-lang/luau at tag 0.748 that imports `bench_support` and is not inside a resource directory. All of them are run on every Luau runtime.

- A program runs standalone unless the stock `luau` CLI fails it. A timeout of `luau` does not drop a program; it is a timeout of that column.
- A standalone program is left out of the mean, for every runtime alike, only when a pinned runtime failed it in this run with the failure `expected_failures` lists for that runtime: status `failed`, and the `match` found in the message. These are programs that need a global the rival does not provide. The page lists each one with the runtime and the reason.
- Nothing else takes a program out. A timeout does not, listed or not: the runtime that timed out has no mean. Nothing a Fino column does takes a program out, and that includes the baseline. A listed failure that did not happen takes nothing out and is an error.
- The rest are the compared programs.

A runtime's cell is the geometric mean of its per-benchmark medians over all benchmarks of the compared programs. A runtime that fails or times out on any compared program has no mean: its cell shows the outcome and how many programs it did not complete, and it is not ranked. Every ranked column is thus a mean over the same benchmarks, and failing a slow program can never improve a column's place.

Three mechanical changes are applied to the staged copies for all runtimes alike: files are staged as `.luau`, the `script and require(script.Parent.bench_support) or …` import becomes a plain relative `require`, and `bench_support` is the scoreboard's stand-in ([support/bench_support.luau](support/bench_support.luau)) so the harness controls the run count. The stand-in does not collect garbage between calls on any runtime. A full collection cannot be asked for everywhere: Lune and Seal reject `collectgarbage("collect")`, and Zune and Lute have no `collectgarbage`. A call may therefore pay for garbage the call before it made.

## Statistics

- Within a row the runtimes take turns. Every repetition runs each runtime once before the next repetition starts, and the starting runtime rotates.
- A cell is the median of its samples. Its spread is the interquartile range, or the full range below four samples.
- The leader of a row is the best median among Fino and the contenders. Reference columns are compared with the leader and cannot lead. Columns with equal best medians share first place.
- `vs_first` is how many times worse than the leader a cell is. `within_5pct` is `vs_first <= 1.05`.
- Two cells are within noise of each other when their spreads overlap. A row is marked within noise when the leader's spread overlaps another contender's.
- `results.json` records the CPU model, core count, kernel, memory, the load averages and, for each cell, the load and the cores other processes used while it was measured.

All of this is computed in `scoreboard.py` and stored in `results.json`. The page only displays it.

## Failures and timeouts

A runtime that fails or times out in any run of a row has no result on that row. The runs it completed before are discarded, the cell shows `failed` or `timeout`, and the cell is never ranked: it cannot lead, it has no distance from first, and the other columns are ranked as if it were absent.

Every failure and every timeout makes the command exit with status 1, unless the manifest lists it under `expected_failures`:

```json
{
  "row": "http-*",
  "runtime": "seal",
  "status": "failed",
  "match": "server exited .*\\(exit 101\\)|server exited with 101",
  "reason": "why this is known"
}
```

- `row` is a row id with shell wildcards, or `luau-bench:<path>` for a suite program.
- `runtime` is the id of a pinned runtime, or `baseline-fino`.
- `status` is `failed` or `timeout`. `match` is a regular expression searched in the recorded message. A different failure on the same cell is unexpected.
- A listed failure that does not happen is an error: the cell or program is reported and the command exits with status 1 until the entry is removed. An entry therefore cannot stay behind and excuse a later regression.
- No entry can name a Fino column under test. The command refuses to start, with status 2, when an entry names `fino`, a Fino column id or anything else that is not a pinned runtime or `baseline-fino`. It refuses unknown keys too.
- `baseline-fino` entries apply only to the column that `--baseline LABEL` names. The manifest has two, for what Fino at f9ac92e cannot do: finish 1,000,000 tasks within the limit, and decode `twitter.json`. They make those two cells `known` on the baseline column. The cells stay unranked.

What an entry does is limited to this:

| Entry | The cell | The exit status | The suite |
| --- | --- | --- | --- |
| `failed` for a pinned runtime, and it fails that way | `failed (known)`, not ranked | not affected | a `luau-bench:` program leaves the mean for every runtime |
| `timeout` for a pinned runtime, and it times out | `timeout (known)`, not ranked | not affected | the program stays; the runtime has no mean |
| `baseline-fino`, on the `--baseline` column | `known`, not ranked | not affected | the program stays; the baseline has no mean |
| any entry, and the listed failure does not happen | the result, with a note | 1 | nothing is left out |
| any entry, and something else goes wrong | `unexpected`, not ranked | 1 | nothing is left out |

A Fino column that is not the baseline has no row in this table: whatever it fails is unexpected.

## The held-back rule

Some upstream bench files are reserved for a separate checker. A file is held back when the first byte of `sha256("fino-held-back-v1:" + path)` is below `0x33`, where `path` is relative to the luau repository root, in the form `bench/tests/base64.lua`.

The fetch step filters the luau source archive while it downloads. The archive is never written to disk, whole or in part, and neither is a held-back file: the rule runs on each member's name, and the bytes of a held-back member only pass through the decompressor on the way to the next member. The archive's SHA-256 is known only at its last byte, so the kept files go to a `.partial-<pid>` directory first. That directory becomes the cached tree when the digest matches the manifest and is deleted when it does not, or when the download is interrupted. The scoreboard reports only how many files were held back. A program that needs a held-back module does not run standalone and is left out.

Do not download or unpack the luau source archive by other means when working on the scoreboard.

## The cache

Downloads and unpacked trees are written under a temporary name and renamed into place when complete. Ctrl-C and `SIGTERM` remove the temporary name, and the next run removes what a killed run left. Each unpacked tree has a `<tree>.tree-sha256` file beside it with a digest of its paths and contents, taken when the verified archive was unpacked. A tree is used again only if it still has that digest; otherwise it is unpacked again from the archive, after the archive has been checked against the manifest again. The digest catches an interrupted unpack and accidental changes. It does not protect against someone who can write to the cache.

## Add a runtime

1. Add an entry under `runtimes` in [manifest.json](manifest.json) with the release asset URL, the archive kind (`zip` or `tar`), the path of the binary inside it, the command template and `role` (`contender` or `reference`). Set `sha256` from the publisher's checksum file. If there is none, run the scoreboard once: the mismatch message prints the digest of the download.
2. Add `programs/<row>/<runtime>.luau` for each row the runtime can do. Rows that are pure Luau already work through `luau.luau`.
3. Record what it cannot do in `programs/unsupported.json`.
4. Run `scoreboard.py --quick --runtimes <runtime>` and fix what fails. A failure that belongs to the runtime goes under `expected_failures` with its outcome, a `match` for its message and the reason.

To mark a pinned runtime as unobtainable, replace its `asset` with `"unavailable": "the reason"`. A download or build that fails at run time is recorded the same way in `results.json`, and the scoreboard carries on with the runtimes it has.

## Known limits

- The numbers describe one machine. Client and server share it in the HTTP rows, so wrk's two threads compete with the server for cores.
- Each runtime runs with its default settings. Lune, Zune and Seal compile hot functions to native code by default; the stock `luau` CLI does so only in the `luau --codegen` column.
- The runtimes embed different Luau versions (the page lists them), so the suite compares runtimes as shipped, not one VM under different hosts.
- In-script timers exclude process start, which has its own row.
- LuaJIT is built from source with `make`, so its numbers depend on the local compiler.
- The executable-size row counts only the main binary. Zune also ships its standard library as Luau source next to the binary.
- Lune has no zero-delay yield that is faster than `task.wait()`, which sleeps about 1 ms. Its tasks cells say so. At 1,000,000 tasks Lune reports `out of Lua stack` and exits after about 5 s.
- The harness keeps the first 4 MiB of a program's output and drops the rest.
- What other processes used is measured from `/proc/stat`. On a system without it, only the load average is recorded and no cell is marked.
- Without the stock `luau` column (`--runtimes` without `luau`), the suite takes the standalone programs to be those at least one runtime did not fail.
- The nightly workflow in `.github/workflows/scoreboard.yml` has not been run yet. Hosted runners are shared machines and will produce noisier numbers than a dedicated one. It measures the tip of `main` as a build under test, with no baseline, so it fails until Fino finishes 1,000,000 tasks within the limit and decodes `twitter.json`.
