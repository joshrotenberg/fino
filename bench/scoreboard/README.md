# Luau runtime scoreboard

One command measures Fino against the other standalone Luau runtimes and writes a table: Lune, Lute, Zune and Seal as contenders, with Bun, Node.js, LuaJIT and the stock `luau` CLI as reference columns.

```sh
cargo build --locked --release -p fino --bin fino --features mcp,sqlite
target/release/fino bench/scoreboard/scoreboard.luau --fino main=target/release/fino --out scoreboard-out
```

The harness is a Fino script itself. The Fino that runs it and the Fino builds it measures need not be the same.

The command downloads the runtimes pinned in [manifest.json](manifest.json), checks each archive against its SHA-256, runs every row for every runtime, and writes two files into `--out`:

- `results.json` holds every sample, the medians and spreads, the machine description, and the computed rankings.
- `index.html` is a self-contained page (inline CSS and script, no remote resources, light and dark) with the table, the leader of each row and Fino's distance from first.

It also prints the table as plain text. The exit status is 1 when a runtime fails or times out on any row or on any program of the Luau benchmark suite, unless `expected_failures` in the manifest lists that failure for a pinned runtime. A Fino build under test is never excused. [Failures and timeouts](#failures-and-timeouts) has the rules. The status is 2, after a message and with no results written, when the arguments or the manifest are wrong.

Ctrl-C ends a run with status 130 and writes no results: `--out` stays as it was, and nothing the harness started keeps running.

## Run it

You need Linux on x86-64, a Fino built with the command above, [hyperfine](https://github.com/sharkdp/hyperfine), [wrk](https://github.com/wg/wrk), GNU `time` at `/usr/bin/time`, `curl`, `unzip` and `xz` for the downloads, and `make` with a C compiler for LuaJIT. The rest is on every Linux system: `sh`, `tar`, `find`, `sha256sum`, `realpath`, `getconf`, `prlimit`, `setsid` and `setpriv`. On Ubuntu 24.04: `sudo apt-get install hyperfine wrk time curl unzip xz-utils build-essential`.

Below, `scoreboard.luau` stands for `fino bench/scoreboard/scoreboard.luau`.

| Command | What it does | Time on a 4-core machine |
| --- | --- | --- |
| `scoreboard.luau --fino main=PATH --quick` | Smoke test: one short run per cell | about 9.5 minutes with Fino at f9ac92e; 3 of them are the tasks rows, where Fino takes about 50 s for 16,000 tasks and runs into the 120 s limit at 1,000,000 |
| `scoreboard.luau --fino main=PATH` | The full run described below | about 2 hours (estimated from the smoke test; HTTP alone is about 55 minutes) |

- Pass `--fino LABEL=PATH` once per Fino build to compare. Each build gets its own column.
- A Fino binary must stay the same file for the whole run. The command exits with status 1 when one changed meanwhile, for example because a build replaced it.
- `--baseline LABEL` names one of those columns as a reference build that is not under test, such as the commit a branch started from. Only that column gets the known failures the manifest lists for `baseline-fino`. Without the option every Fino column is under test.
- Never give `--baseline` for a build under test. The option excuses that column's listed failures, so a run that passes with it says nothing about the build. The page heads the column "not under test" for that reason. Give it for the build you compare against, or not at all.
- `--only start,http,tasks,vm,json,io` selects row groups, and `--runtimes lune,zune` selects pinned runtimes.
- `--upstream-filter REGEX` runs a subset of the Luau benchmark suite.
- Results go to `--out` (default `bench/scoreboard/out`) and downloads are kept in `--cache` (default `bench/scoreboard/.cache`). Both defaults are ignored by Git. `--offline` uses the cache only. Use a cache directory from one run at a time.
- `--render results.json` rebuilds the page without measuring.
- `scoreboard.luau --help` lists the run counts and durations you can override, such as `--http-seconds` and `--reps`.

Use a quiet machine for numbers you intend to quote. The scoreboard watches the machine around every measurement, for the whole run:

- It samples the 1-minute load average before and after each measurement and records the highest value, for the run and for each cell.
- It takes the CPU time of the whole machine during each measurement from `/proc/stat` and subtracts the CPU time of the processes it measured. The rest is what other processes used, and it is added up per cell.
- A cell is marked `busy machine` when other processes used more than a quarter of the machine's cores while it was measured, which is 1 core of 4. Cells measured for less than 0.2 s in total are not judged.
- The page has a `Busy machine` banner when any cell is marked, or when the load average went above the number of cores. The benchmarks alone do not cause that: the busiest row is HTTP, with the server and wrk's two threads.

The ranking, the suite rules, the expected-failure matching, the exit status, the page and the fetch filter have self-tests that need no pinned runtime and no network:

```sh
fino test bench/scoreboard/tests
```

The commands are in this directory, their modules in [lib](lib) and the row groups in [lib/groups](lib/groups).

`fino check` passes on all of them, on the tests, on every `programs/*/fino.luau` and on the shared `luau.luau` programs. It cannot pass on some programs written for another runtime: the `zune.luau` files use Zune's global `zune`, and some `lune.luau` files import `@lune/` modules that Fino does not have.

## How rows are defined

Each row has one program per runtime in `programs/<row>/`. The harness looks for `<runtime>.*` first, then for the shared file of the runtime's family: `luau.luau` for every Luau runtime, `js.js` or `js.mjs` for Bun and Node.js. Fino uses `fino.luau`, then `luau.luau`. A runtime with no program for a row shows `n/a`, and [programs/unsupported.json](programs/unsupported.json) gives the reason.

A program prints `key=value` tokens. The harness reads its metric from them and checks the answer first. A wrong answer, a crash or a missing token is a failure and never a time.

| Group | Rows | Measured | Checked |
| --- | --- | --- | --- |
| Start | hello script, peak memory, executable size | 200 timed starts per runtime, from ten `hyperfine -N --warmup 20 --runs 20` invocations; peak resident size from GNU `time` | standard output is exactly `Hello, World!` |
| HTTP | plaintext and JSON at 8, 64 and 1,024 connections | `wrk -t2 -d15s`, median of five runs, after a 2 s warm-up; requests per second, p50 and p99 latency, socket errors | every response: status 200 and the exact body ([support/wrk_check.lua](support/wrk_check.lua)); headers before and after each run |
| Tasks | spawn 16,000 and 1,000,000 tasks that each yield twice | in-script wall time, 120 s limit | the count of finished tasks; before timing, both probes of the chosen yield |
| VM | `fib(32)`, a 30,000,000-iteration loop, 10,000,000 `math.floor` calls, the Luau benchmark suite | in-script time | the numeric result |
| JSON | decode and encode `canada.json`, `citm_catalog.json`, `twitter.json` (its 197 integers above 2^53 − 1 cut to 15 digits) | MB of input per second, five passes per launch | the re-encoded document equals the input |
| Files and processes | write and read 100 MiB, list 10,000 files, spawn 200 processes | in-script time | size and SHA-256 of the file on disk, entry count, exit count |

- **Start** does not run one `hyperfine --runs 200` per runtime. Ten rounds go through the runtimes in turn, and each round gives a runtime one `hyperfine -N --warmup 20 --runs 20`. The 200 times are pooled into one median. A runtime's starts are therefore spread over the whole measurement, and each round begins with its own 20 warm-up starts.
- **HTTP** follows the plaintext and JSON serialization requirements of [TechEmpower FrameworkBenchmarks](https://github.com/TechEmpower/FrameworkBenchmarks) at commit `57d92fbec6f8fd7431bc77326dd0484e60c96e20`: the fixed body, `Content-Type`, `Server` and `Date` headers, `Content-Length` or `Transfer-Encoding`, and a JSON object built for each request. The load profile is the scoreboard's own: wrk without pipelining. Every cell shows its socket errors (failed connects, reads and writes, and timeouts) as a share of the requests, pooled over all runs of the cell. The cell is judged once, on that pooled share, so no single run decides and the order of the runs does not matter. Up to 1%, the cell is ranked. Above 1%, the cell keeps its throughput, greyed, and is not ranked. That costs a pinned runtime its place on the row and nothing else. For a Fino column it also makes the command exit with status 1.
- **Tasks** spawn tasks that each yield to the scheduler twice. The time runs from before the first spawn until the last task finishes. Each runtime uses the fastest yield that lets other tasks and due timers run. [The tasks yield](#the-tasks-yield) has the two probes, the candidates and their times.
- **JSON** documents come from [nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark) at a pinned commit and are fetched at run time. The comparison allows what Lua tables cannot express: an empty array may come back as an empty object, and an object member whose value is `null` may be dropped. Numbers must agree to 12 significant digits. [The twitter.json integers](#the-twitterjson-integers) says which copy of that document is measured.

### The tasks yield

Runtimes spell "let the other tasks run, then continue" differently, and the spellings do not cost the same. One rule decides for every runtime: each runtime uses the fastest yield that lets other tasks and due timers run.

[programs/tasks/yields.json](programs/tasks/yields.json) lists every candidate for each runtime, what the two probes said about it, its best times and the one the scoreboard uses. Each tasks program implements all of its candidates and both probes. [yield_candidates.luau](yield_candidates.luau) applies the rule:

1. **Other tasks run.** Three traced tasks must run all three first steps, then all three second steps, then all three third steps: `a1 a2 a3 b1 b2 b3 c1 c2 c3`. Each task then yielded exactly twice, and each yield let both other tasks run.
2. **Due timers run.** One task sets a 5 ms timer and then does nothing but yield for 0.2 s. The timer must fire during that loop. Some yields continue the task from a queue that the runtime empties before it looks at its timers. Tasks that yield that way take turns with each other, and everything else the runtime has to do waits until they all stop. Such a yield fails this probe.
3. A candidate that fails either probe is excluded, whatever its times. Nobody excludes a candidate by hand: the reason in the table is what the probe found, and `yields.json` records it.
4. The candidates are timed in turn at 16,000 and at 1,000,000 tasks. A candidate is judged by its best time over the launches, which other load on the machine disturbs least.
5. Among the qualifying candidates, those within 5% of the lowest time at 16,000 tasks are level there. Of these, the one with the lowest time at 1,000,000 tasks is the fastest, and those within 5% of it at that size are level with it. The winner is the first of the level candidates in the order `yields.json` lists them, which starts with the yield the runtime documents for the purpose.

The scoreboard repeats both probes for the chosen yield before it times a row, on the machine and with the binary it measures. Both tasks rows fail for a runtime whose chosen yield fails a probe. The timer probe also gives the time of a lone yield, the 0.2 s divided by the number of yields. From 50 µs on, the yield waits for something, and the runtime's tasks cells say "not zero-delay" with the time.

The measurement that the choices rest on, with `--runs 40 --large-runs 5` on a 4-core machine. Other jobs kept its 1-minute load average between 5 and 15 meanwhile, which is why the best time is the one to read.

| Runtime | Yield | Other tasks run | Due timer runs | A lone yield takes | 16,000 tasks: best (median) | 1,000,000 tasks: best (median) | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Lune | `task.wait()` | yes | yes | 1.1 ms | 65.9 ms (86.9 ms) | fails | **chosen** |
| Lune | `task.wait(0)` | yes | yes | 1.1 ms | 62.9 ms (87.2 ms) | fails | qualifies |
| Lune | `task.defer(task.spawn, coroutine.running()) coroutine.yield()` | yes | yes | 1.5 µs | 84.8 ms (95.5 ms) | timeout | qualifies |
| Lune | `task.defer(coroutine.resume, coroutine.running()) coroutine.yield()` | yes | yes | 1.6 µs | 80.7 ms (97.4 ms) | timeout | qualifies |
| Lune | `task.defer(coroutine.running()) coroutine.yield()` | no |  |  |  |  | excluded: three tasks never finish: the yield does not resume |
| Lute | `task.wait()` | yes | yes | 0.5 µs | 35.4 ms (43.4 ms) | 3.31 s (3.35 s) | qualifies |
| Lute | `task.wait(0)` | yes | yes | 0.5 µs | 34.5 ms (45.8 ms) | 3.45 s (3.67 s) | qualifies |
| Lute | `task.defer(coroutine.running()) coroutine.yield()` | yes | yes | 0.2 µs | 21.6 ms (28.6 ms) | 1.70 s (1.87 s) | qualifies |
| Lute | `task.deferSelf()` | yes | yes | 0.2 µs | 19.6 ms (26.2 ms) | 1.60 s (1.66 s) | **chosen** |
| Zune | `task.wait()` | yes | yes | 109 µs | 18.0 ms (23.1 ms) | 1.63 s (1.75 s) | **chosen** |
| Zune | `task.wait(0)` | yes | yes | 110 µs | 18.8 ms (26.1 ms) | 1.63 s (1.77 s) | qualifies |
| Zune | `task.defer(coroutine.running()) coroutine.yield()` | yes | no | 0.1 µs | 17.1 ms (22.4 ms) | 1.46 s (1.50 s) | excluded: a 5 ms timer did not fire during 1,571,350 yields over 0.2 s |
| Zune | `task.delay(0, coroutine.running()) coroutine.yield()` | yes | yes | 103 µs | 19.7 ms (24.2 ms) | 1.72 s (1.80 s) | qualifies |
| Bun | `await null` | yes | no | 0.2 µs | 9.3 ms (16.0 ms) | 341.0 ms (367.2 ms) | excluded: a 5 ms timer did not fire during 1,270,210 yields over 0.2 s |
| Bun | `await new Promise((resolve) => setImmediate(resolve))` | yes | yes | 1.2 µs | 25.6 ms (45.3 ms) | 1.19 s (1.30 s) | **chosen** |
| Bun | `await new Promise((resolve) => setTimeout(resolve, 0))` | yes | yes | 1.1 ms | 30.0 ms (52.7 ms) | 1.56 s (2.08 s) | qualifies |
| Bun | `await new Promise((resolve) => process.nextTick(resolve))` | yes | no | 0.4 µs | 30.5 ms (60.1 ms) | 1.02 s (1.41 s) | excluded: a 5 ms timer did not fire during 568,727 yields over 0.2 s |
| Bun | `await scheduler.yield()` | yes | yes | 2.4 µs | 38.4 ms (73.9 ms) | 1.85 s (2.51 s) | qualifies |
| Node.js | `await null` | yes | no | 0.1 µs | 25.5 ms (42.8 ms) | 2.36 s (2.96 s) | excluded: a 5 ms timer did not fire during 1,438,079 yields over 0.2 s |
| Node.js | `await new Promise((resolve) => setImmediate(resolve))` | yes | yes | 1.5 µs | 76.4 ms (109.8 ms) | 4.93 s (5.81 s) | **chosen** |
| Node.js | `await new Promise((resolve) => setTimeout(resolve, 0))` | yes | yes | 1.2 ms | 96.1 ms (127.3 ms) | 4.17 s (4.39 s) | qualifies |
| Node.js | `await new Promise((resolve) => process.nextTick(resolve))` | yes | no | 0.6 µs | 75.6 ms (113.4 ms) | 3.52 s (3.99 s) | excluded: a 5 ms timer did not fire during 310,760 yields over 0.2 s |
| Node.js | `await scheduler.yield()` | yes | yes | 1.0 µs | 88.2 ms (135.2 ms) | 4.87 s (5.46 s) | qualifies |

- **Zune**'s `task.defer(coroutine.running())` idiom is excluded by the timer probe: the task made 1.5 million yields in 0.2 s and the 5 ms timer did not fire. It passes the first probe, because tasks that all yield this way do take turns. Its times are in the table, and they are the lowest Zune has at both sizes. `task.wait()`, `task.wait(0)` and `task.delay(0, …)` let the timer fire. The first two are level, so the first listed, `task.wait()`, is used. It is 5% behind the excluded idiom at 16,000 tasks and 12% at 1,000,000. A lone `task.wait()` takes about 0.1 ms in Zune, so Zune's tasks cells say that it is not a zero-delay yield.
- **Lute**'s same idiom passes both probes: in Lute the timer fired while the task was yielding. `task.deferSelf()` passes too and was the faster of the two here, by 10% at 16,000 tasks and 6% at 1,000,000. The two are close: in other measurements on this machine they were level, or the other way round. Lute's `task.wait()` passes and costs about twice as much.
- **Lune**'s `task.defer` does not resume the thread that calls it, and the two ways around that are slower than `task.wait()`, which sleeps about 1 ms. Lune's tasks cells say that it is not a zero-delay yield. `task.wait()` and `task.wait(0)` are level.
- **Bun and Node.js** are reference columns. `await null` and `process.nextTick` fail the timer probe the same way Zune's idiom does: both continue from a queue that is emptied before the event loop gets a turn. `setImmediate` is one turn of the event loop.

Fino at f9ac92e takes about a minute for 16,000 tasks and does not finish 1,000,000, so its two candidates were measured with `--counts 2000,16000 --runs 15 --large-runs 3`, on main (f9ac92e) and on a faster build. Both candidates pass both probes on both builds, and they are level on the faster one:

| Runtime | Yield | Other tasks run | Due timer runs | A lone yield takes | 2,000 tasks: best (median) | 16,000 tasks: best (median) | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Fino (main) | `scope.wait()` | yes | yes | 2.5 µs | 353.2 ms (400.5 ms) | 50.18 s (54.81 s) | **chosen** |
| Fino (main) | `scope.wait(0)` | yes | yes | 3.1 µs | 385.5 ms (414.4 ms) | 48.47 s (57.80 s) | qualifies |
| Fino (candidate) | `scope.wait()` | yes | yes | 0.9 µs | 103.5 ms (140.6 ms) | 23.12 s (23.62 s) | **chosen** |
| Fino (candidate) | `scope.wait(0)` | yes | yes | 1.0 µs | 101.5 ms (146.1 ms) | 23.28 s (26.29 s) | qualifies |

`scope.wait()` is the yield that [docs/task-scheduler.md](../../docs/task-scheduler.md) documents: "An omitted duration queues the continuation for the next turn." `scope.wait(0)` is the same call with the default written out. The program uses nothing but `@fino/task`.

```sh
fino bench/scoreboard/yield_candidates.luau --fino main=target/release/fino
```

The command prints these tables for your machine. It exits with status 1 when a `chosen` entry fails a probe or is more than 5% behind the winner at either size. A size at which either of the two has fewer than three launches does not count against the choice. With `--record` it writes the probes, the times and the winner into `yields.json`; a self-test then checks that every `chosen` entry is the winner by the recorded numbers. To dispute a choice, add the yield you have in mind to the runtime's tasks program and to `yields.json`, and run the command.

### The twitter.json integers

`twitter.json` as published has 197 integers above 2^53 − 1, the tweet and user ids. A double cannot hold them exactly, and runtimes differ in what they do about that: Fino's `json.decode` rejects such a number, the others read the nearest double. A row where one runtime does different work, or none, compares nothing.

Every runtime is therefore measured on the same copy of the document, in which those 197 integers are cut short:

- `shorten_integers` in [lib/groups/json.luau](lib/groups/json.luau) makes the copy at run time. It cuts every integer literal beyond ±(2^53 − 1) to its first 15 digits, so `505874924095815681` becomes `505874924095815`. Fifteen digits always fit.
- Nothing else changes. Strings are skipped, including the `id_str` members that hold the same ids as text, and numbers with a fraction or an exponent stay as they are. The copy is 591 bytes shorter than the 631,514 bytes of the original.
- The manifest pins both files by SHA-256: the download under `data."twitter.json".sha256` and the copy under `safe_integers.sha256`, with the count of 197. A run whose copy differs measures nothing on these rows and reports why.
- `canada.json` and `citm_catalog.json` have no such integer and are measured as published.

Which runtimes accept the published file is a separate note in the page's Method section, marked "Strictness, not ranked", and `json_strictness` in `results.json`. Each runtime decodes and encodes the published file once for it. The note is not a row: it has no time, no rank and no effect on the exit status, and no manifest entry excuses anything for it.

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

All of this is computed by `scoreboard.luau` and stored in `results.json`. The page only displays it.

## Missing runtimes

A runtime that is not measured is listed in `results.json` and on the page with one of two states:

| State | When | The exit status |
| --- | --- | --- |
| `left out` | `--runtimes` does not name it, `--offline` was given and the cache has nothing of it, or the manifest marks it `unavailable` because there is no build for this platform | not affected |
| `unavailable` | a `--fino` binary is not an executable file or fails `--version`; a pinned runtime cannot be downloaded, has the wrong SHA-256, cannot be unpacked or built, does not start, or reports another version | 1, and the nightly job fails |

The other runtimes are still measured.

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
- No entry can name a Fino column under test. The command refuses to start when an entry names `fino`, a Fino column id or anything else that is not a pinned runtime or `baseline-fino`. It refuses unknown keys too.
- `baseline-fino` entries apply only to the column that `--baseline LABEL` names. The manifest has one, for what Fino at f9ac92e cannot do: finish 1,000,000 tasks within the limit. It makes that cell `known` on the baseline column. The cell stays unranked.

What an entry does is limited to this:

| Entry | The cell | The exit status | The suite |
| --- | --- | --- | --- |
| `failed` for a pinned runtime, and it fails that way | `failed (known)`, not ranked | not affected | a `luau-bench:` program leaves the mean for every runtime |
| `timeout` for a pinned runtime, and it times out | `timeout (known)`, not ranked | not affected | the program stays; the runtime has no mean |
| `baseline-fino`, on the `--baseline` column | `known`, not ranked | not affected | the program stays; the baseline has no mean |
| any entry, and the listed failure does not happen | the result, with a note | 1 | nothing is left out |
| any entry, and something else goes wrong | `unexpected`, not ranked | 1 | nothing is left out |

A Fino column that is not the baseline has no row in this table: whatever it fails is unexpected.

### The nightly run of main

The nightly workflow measures the tip of `main` as a column under test, with no `--baseline`, so `scoreboard.luau` exits with status 1 for as long as `main` fails any row. A job that is red every night for a known reason cannot show a new one. [known_main.luau](known_main.luau) therefore decides the job, after the run, from `results.json` and [known-main.json](known-main.json):

```sh
fino bench/scoreboard/known_main.luau out/results.json --fino LABEL --exit-status STATUS
```

- It exits 0 when every problem of the run is a failure of the `main` column that `known-main.json` lists, and every listed failure happened.
- It exits 1 on any other problem, in any column: a new failure or timeout, a rival's unlisted failure, an unranked Fino cell, a stale manifest entry, an unavailable runtime, a group that stopped early. It also exits 1 when the run has no rows.
- It exits 1 when a listed failure no longer happens, or happens another way. The entry has to be removed, so the list can only shrink.
- It exits 2 when its arguments or `known-main.json` cannot be used.
- It prints the list with what happened to each entry, and the workflow puts that in the job summary.

Each entry names a `row`, the expected failure (`status`, and `match`, a text the recorded message must contain) and `removed_by`, the issue or pull request that will remove it. The list has one entry: `tasks-1000000` times out, until [#235](https://github.com/joshrotenberg/fino/pull/235).

`known-main.json` is not the manifest. Only `known_main.luau` reads it, after the scoreboard has finished. It changes no cell, no ranking and no exit status of `scoreboard.luau`, and it says nothing about any other `--fino` column: a candidate build that times out at 1,000,000 tasks still makes the scoreboard exit with status 1.

## The held-back rule

Some upstream bench files are reserved for a separate checker. A file is held back when the first byte of `sha256("fino-held-back-v1:" + path)` is below `0x33`, where `path` is relative to the luau repository root, in the form `bench/tests/base64.lua`.

The fetch step filters the luau source archive while it downloads. The archive is never written to disk, whole or in part, and neither is a held-back file. It is downloaded twice. The first pass goes through `tar -t`, which prints the members' names, and the rule runs on those. The second pass goes through a `tar -x` that is given the names that remain; the bytes of the other members only pass through the decompressor on the way to the next one. The archive's SHA-256 is known only at its last byte, so the kept files go to a temporary directory first. That directory becomes the cached tree when both passes had the digest the manifest pins and is deleted when one did not, or when the download is interrupted. The scoreboard reports only how many files were held back. A program that needs a held-back module does not run standalone and is left out.

Do not download or unpack the luau source archive by other means when working on the scoreboard.

## Origin and licence of the fetched files

The repository contains none of these files. Each is fetched at run time from the pinned commit or tag.

- The Luau benchmark programs are the `bench` directory of [luau-lang/luau](https://github.com/luau-lang/luau) at tag 0.748, which is under the MIT License. Some programs come from other authors and carry their own notice, among them MIT and BSD licences.
- `canada.json`, `citm_catalog.json` and `twitter.json` are from [nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark), which is under the MIT License. It took `canada.json`, the border of Canada as GeoJSON, from [json_benchmark](https://github.com/mloskot/json_benchmark), and `citm_catalog.json` from [json-parsers-benchmark](https://github.com/RichardHightower/json-parsers-benchmark). `twitter.json` is a search result of public tweets. The repository states no separate licence for the three files.

## The cache

Downloads and unpacked trees are written under a temporary name and renamed into place when complete. The temporary name is removed when the run is interrupted or killed: Fino does it on Ctrl-C, and a small shell that waits for the harness to end does it after `SIGTERM` or `SIGKILL`. The next run removes what is left anyway. Each unpacked tree has a `<tree>.tree-sha256` file beside it with a digest of its paths and contents, taken when the verified archive was unpacked. A tree is used again only if it still has that digest; otherwise it is unpacked again from the archive, after the archive has been checked against the manifest again. The digest catches an interrupted unpack and accidental changes. It does not protect against someone who can write to the cache.

## Add a runtime

1. Add an entry under `runtimes` in [manifest.json](manifest.json) with the release asset URL, the archive kind (`zip` or `tar`), the path of the binary inside it, the command template and `role` (`contender` or `reference`). Set `sha256` from the publisher's checksum file. If there is none, run the scoreboard once: the mismatch message prints the digest of the download.
2. Add `programs/<row>/<runtime>.luau` for each row the runtime can do. Rows that are pure Luau already work through `luau.luau`.
3. For the tasks rows, list every yield the runtime offers under `candidates` in `programs/tasks/yields.json`, the one it documents for the purpose first, each with its `code`. Implement all of them and both probes in `programs/tasks/<runtime>.luau`, as the other tasks programs do. Then run `yield_candidates.luau --runtimes <runtime> --record`, which writes the probes, the times and the choice.
4. Record what it cannot do in `programs/unsupported.json`.
5. Run `scoreboard.luau --quick --runtimes <runtime>` and fix what fails. A failure that belongs to the runtime goes under `expected_failures` with its outcome, a `match` for its message and the reason.

To mark a pinned runtime as unobtainable, replace its `asset` with `"unavailable": "the reason"`. It is then [left out](#missing-runtimes).

## Known limits

- The numbers describe one machine. Client and server share it in the HTTP rows, so wrk's two threads compete with the server for cores.
- Each runtime runs with its default settings. Lune, Zune and Seal compile hot functions to native code by default; the stock `luau` CLI does so only in the `luau --codegen` column.
- The runtimes embed different Luau versions (the page lists them), so the suite compares runtimes as shipped, not one VM under different hosts.
- In-script timers exclude process start, which has its own row.
- LuaJIT is built from source with `make`, so its numbers depend on the local compiler.
- The executable-size row counts only the main binary. Zune also ships its standard library as Luau source next to the binary.
- Lune's and Zune's fastest qualifying yield is `task.wait()`, which is not a zero-delay yield in either: a lone call takes about 1.1 ms in Lune and about 0.1 ms in Zune. Their tasks cells say so. At 1,000,000 tasks Lune reports `out of Lua stack` and exits after about 5 s.
- The harness keeps the first 4 MiB of a program's output and drops the rest.
- What other processes used is measured from `/proc/stat`. On a system without it, only the load average is recorded and no cell is marked.
- Without the stock `luau` column (`--runtimes` without `luau`), the suite takes the standalone programs to be those at least one runtime did not fail.
- The nightly workflow in `.github/workflows/scoreboard.yml` uses hosted runners. They are shared machines and give noisier numbers than a dedicated one. [The nightly run of main](#the-nightly-run-of-main) says when the job passes.
