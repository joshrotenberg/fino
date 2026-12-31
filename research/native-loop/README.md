# Native calls and interrupts in a Luau loop

A local Fino release run on Apple M4 Pro found two independent costs in the million-iteration loop from [issue #17](https://github.com/joshrotenberg/fino/issues/17). Inlining moved the direct call's loop into an interpreted frame. The interrupt callback also added time when the loop stayed native.

## Where the loop executes

| How the script calls the kernel | CLI median (ms) | Embedded median (ms) | Native frame before / after | Location of loop in bytecode executed by this call |
| --- | ---: | ---: | --- | --- |
| Direct local alias | 12.868 | 12.868 | false / false | Inlined into unannotated top level |
| Read function from a table | 9.045 | 9.069 | true / true | Called annotated kernel |
| Direct call inside an annotated caller, reached through a table | 9.144 | 9.121 | true / true | Inlined into annotated caller |

All three rows used the normal Fino interrupt hook. The plain CLI fixture measures the uninstrumented kernel. The embedded variant adds a C callback at each boundary of the same loop. It asks Luau whether the immediate Luau caller is executing native code using `lua_incustomexecution(state, 1)`. The loop body contains only the numeric sum. [Frame probe](../../crates/fino/tests/fixtures/native_execution.rs)

The Luau 0.748 bytecode dump says `REMARK inlining succeeded` at the direct call and shows the multiply, add and numeric loop inside the top-level prototype. The table fixture loads the function with `GETTABLEKS` before timing and retains a `CALL` at the timed site. In the third fixture both the plain and the probed dumps show the loop inlined into `run`. On this compiler, an annotated function can trigger higher bytecode optimization for the chunk, while native lowering for a chunk with individual function annotations selects marked non-root prototypes. This explains why the caller's annotation mattered here. [Luau compiler](https://github.com/luau-lang/luau/blob/0.748/Compiler/src/Compiler.cpp#L6134-L6171) · [Native prototype selection](https://github.com/luau-lang/luau/blob/0.748/CodeGen/src/CodeGenLower.h#L52-L66)

## What the interrupt callback costs

The embedded host ran the **same table fixture** in all six cases. Each call ran inside the same kind of active operation without a deadline or pending cancellation request. The no-op hook uses `Lua::set_interrupt` with a callback returning `VmState::Continue`. The Fino hook uses the production `InterruptHandle::install_vm_hook`. [Release probe](../../crates/fino/examples/native_loop_probe.rs)

| Observed Luau frame before / after | No hook (ms) | No-op hook (ms) | Fino hook (ms) |
| --- | ---: | ---: | ---: |
| Interpreter, false / false | 4.900 | 9.405 | 12.853 |
| Native, true / true | 1.143 | 5.793 | 9.069 |

On the native row, installing a no-op callback added 4.650 ms. Switching from that callback to the Fino hook added a further 3.276 ms. The corresponding interpreter increases were 4.505 and 3.448 ms. These differences are per million iterations on this machine and include all work along the selected callback path.

These measurements kept the polling hook as their baseline. The [on-demand hook](#on-demand-hook) has since replaced it. The locked mlua one-shot handle takes a mutex to arm, whereas Fino's signal handler calls an atomics-only request path. A candidate also needs to deliver an active deadline while Luau is busy and allow a caught deadline to be delivered again. The two control hooks in this experiment cannot provide Fino's cancellation semantics. [Fino interruption](../../crates/fino/src/interrupt.rs) · [mlua one-shot handle](https://docs.rs/mlua/0.12.3/src/mlua/luau/interrupt.rs.html)

## Reproduce

Use a codegen-capable release host, Python 3 and a fresh output path. Run from the repository root. The optional Luau 0.748 compiler emits the matching bytecode dumps. Without it the driver still measures times and samples actual frames. [Upstream compiler release](https://github.com/luau-lang/luau/releases/tag/0.748)

```sh
export CARGO_TARGET_DIR="$(mktemp -d)/target"
cargo build --locked --release -p fino --no-default-features --features host --bin fino --example native_loop_probe
out="$(mktemp -d)/native-loop"
python3 research/native-loop/bench.py \
  --fino "$CARGO_TARGET_DIR/release/fino" \
  --probe "$CARGO_TARGET_DIR/release/examples/native_loop_probe" \
  --out "$out" --compiler /path/to/luau-compile
FINO_QUALIFICATION_REPORT="$out/qualification.json" \
  cargo test --locked --release -p fino --no-default-features --features host --test runtime_qualification
cargo test --locked --release -p fino --no-default-features --features host --test input --test shared_deadline --test unix_process
cargo test --locked --release -p fino --no-default-features --features host --lib interrupt::
```

The driver generates both Luau sources per call shape. Each fresh process takes three warmups and nine timed samples using `os.clock()`, checking the checksum `1000001000000` after every call. It rotates the starting case across seven rounds and takes the median of the seven process medians. The driver requires interpreted frames for every JIT-off table trial and native frames for every JIT-on table trial. Every paired frame sample in the embedded variants was stable, including warmups. The saved report includes each process median and SHA-256 hashes of the generated sources, release executables and disassembler. [Measured report](macos-arm64-120b00d.json)

The measured Fino runtime was `120b00db668402c65e2bd9b707a18ff60be6e613`, version 0.1.0, without the `mcp` and `sqlite` features, which were off by default then. The host ran macOS 27.2.1 (26B131) arm64, Rust 1.100.1 (20ddd0171), Cargo 1.100.1, Apple clang 21.0.0 and Python 3.13.0. Cargo.lock SHA-256 was `76fa0e6b71505153e5cc927db4e64b4ce6dd704cba77b9e8633644f1319f50a1`. It pinned mlua 0.12.3, mlua-sys 0.14.0 and luau0-src 0.24.1+luau748.

The existing release qualification observed interpreter and native frames, delivered a host request as typed `Interrupted` in both and evaluated `return 7` on each same VM afterward. The request-to-result samples were 0.146 and 0.044 ms, respectively. The Unix process, input, shared deadline and six interrupt unit tests passed. An additional interactive PTY run sent Ctrl-C after a ready marker in each billion-iteration call shape and read `workspace.quantity == 17` on the next evaluation in the same CLI. [Qualification harness](../../crates/fino/tests/runtime_qualification.rs)

## Pending-request check

On release baseline `b70ca2eb56d6b8db7d00fc08a37e23ebd98187bd`, the compiler emitted a call to `take_pending` on every VM interrupt poll. Keeping the pending-bit check in that small function and moving the owner lookup and compare-exchange into a cold helper lets the compiler inline the common check. Both builds install Fino's hook. They use the same atomic ordering, ownership check and deadline polling frequency.

| Million-iteration workload | Before (ms) | After (ms) | Median of paired differences (ms) |
| --- | ---: | ---: | ---: |
| CLI, direct | 13.047 | 12.091 | −1.054 |
| CLI, table | 9.202 | 8.204 | −0.979 |
| Embedded table, interpreter | 13.837 | 11.921 | −1.891 |
| Embedded table, native | 10.244 | 8.206 | −2.049 |
| Embedded table, interpreter with active deadline | 20.112 | 19.901 | −0.171 |
| Embedded table, native with active deadline | 18.674 | 18.268 | −0.433 |

Each row comprises eight pairs of fresh processes, alternating build order. The two deadline rows wrap the workload in a 30-second deadline. This probe mode requires the Fino hook to deliver expiration while Luau is running. All 1,152 calls produced `1000001000000`. Both VM frame probes matched the requested execution mode on every embedded call. The release host and toolchain versions match the baseline above. The figures describe this host and compiler. [Paired samples and executable hashes](paired-macos-arm64-b70ca2e.json)

To reproduce from the candidate checkout, give both revisions the same deadline-capable probe. The driver checks that the before and after CLI binaries differ and that the two probes differ. Use separate Cargo targets to keep the release outputs distinct.

```sh
run="$(mktemp -d)"
mkdir "$run/baseline"
git archive b70ca2eb56d6b8db7d00fc08a37e23ebd98187bd | tar -x -C "$run/baseline"
cp crates/fino/examples/native_loop_probe.rs "$run/baseline/crates/fino/examples/"
CARGO_TARGET_DIR="$run/before" cargo build --manifest-path "$run/baseline/Cargo.toml" \
  --locked --release -p fino --bin fino --example native_loop_probe
CARGO_TARGET_DIR="$run/after" cargo build --locked --release -p fino --no-default-features --features host --bin fino --example native_loop_probe
python3 -B research/native-loop/compare.py --before "$run/before/release" \
  --after "$run/after/release" --out "$run/results"
```

## On-demand hook

`InterruptHandle::install_vm_hook` now registers its callback with mlua and then clears `lua_callbacks(L)->interrupt`. Luau tests that pointer at every loop back-edge, call and return, in the interpreter and in native code, and calls nothing while it is null. Two things set it:

- `InterruptHandle::request` stores the callback pointer for each VM connected to that handle. It walks a lock-free list and uses only atomics, so the SIGINT handler still makes no locking call. Upstream's own CLI sets the same field from its signal handler, and generated native code reloads it at each check.
- A timer thread wakes at the earliest registered deadline and stores the pointer for every connected VM. While a deadline stays expired it does so again every 5 ms, so an expiry that Luau caught is raised again once 25 ms have passed since its last delivery, as before.

The callback clears the pointer before it reads the pending request and the thread's deadline, and a requester records the request before it stores the pointer. Both sides use sequentially consistent operations: the callback's clear is an atomic swap that completes before its read. So a request either is read by the callback in progress or arrives after the clear and is seen at the next safepoint. With weaker ordering the clear could still sit in the processor's store buffer during the read and then overwrite the requester's pointer, which left the request pending with no callback set. A unit test holds the store buffer full during the callback to exercise this, and lost hundreds of requests per run before the ordering was fixed. A VM detaches when it closes or when its interrupt is replaced through mlua. The detach waits for a store in progress, so no thread writes into a freed VM. [Fino interruption](../../crates/fino/src/interrupt.rs) · [Delivery tests](../../crates/fino/tests/vm_interrupt.rs)

The table shows the best of seven interleaved runs of each script in fresh processes, in milliseconds of `os.clock()` time around the kernel. The host was a shared four-core Intel Xeon at 2.10 GHz running Linux 6.18 x86-64, with Rust 1.100.1 and default features plus `mcp`, `sqlite` and `lua-conversion`. "Polling hook" is Fino at `f9ac92e`. "On-demand hook" also includes the [frozen builtins](../../docs/guide/builtins.md) that let top-level loops run natively. Each kernel ran with and without `--!native` on its first line.

| Kernel | Polling hook | On-demand hook | Lune 0.11.0 | Lute 1.0.0 |
| --- | ---: | ---: | ---: | ---: |
| `fib(32)` | 280 | 80 | 81 | 114 |
| `fib(32)`, `--!native` | 278 | 80 | 78 | 116 |
| 30 million loop turns | 663 | 79 | 78 | 229 |
| 30 million loop turns, `--!native` | 664 | 76 | 77 | 228 |
| 10 million `math.floor` calls | 733 | 26 | 26 | 88 |
| 10 million `math.floor` calls, `--!native` | 677 | 25 | 26 | 87 |

```luau
local function fib(n: number): number
    if n < 2 then return n end
    return fib(n - 1) + fib(n - 2)
end
local r = fib(32)

local s = 0
for i = 1, 30000000 do s += (i % 7) * 0.5 end

local s = 0
for i = 1, 10000000 do s += math.floor(i * 0.5) end
```

On the same host the 30-million-turn loop inside `task.with_timeout(ctx, 5, ...)` took 77 ms, down from 1,468 ms, because an unexpired deadline is no longer polled. Entering and leaving 200,000 empty deadline scopes took 85 to 134 ms against 108 to 129 ms before.

A driver sent SIGINT to 1,000 fresh CLI processes at a random moment 5 to 30 ms after each printed a ready marker, and timed from the signal until `waitpid` returned. The four scripts were a native loop, an interpreted loop that calls a function on each turn, a loop that catches the first interrupt with `pcall` and is timed from a second signal, and a 60-second `ctx.task.wait_until`. Every process exited with status 130 and `evaluation interrupted`.

| Script, 250 processes each | Hook | Median (ms) | 90th percentile (ms) | 99th percentile (ms) | Maximum (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| Native loop | Polling | 1.30 | 4.17 | 6.12 | 6.66 |
| Native loop | On demand | 1.19 | 3.13 | 4.34 | 5.54 |
| Interpreted loop | Polling | 1.24 | 4.15 | 7.70 | 8.22 |
| Interpreted loop | On demand | 1.13 | 3.12 | 4.76 | 5.32 |
| `pcall` loop, second signal | Polling | 1.06 | 4.16 | 5.23 | 5.48 |
| `pcall` loop, second signal | On demand | 1.01 | 3.24 | 5.33 | 7.66 |
| Idle wait | Polling | 5.70 | 9.98 | 12.79 | 15.67 |
| Idle wait | On demand | 5.44 | 9.94 | 11.68 | 12.90 |

The times include process exit. The idle wait is bounded by the task clock's 10 ms sleep slice, which this change leaves alone. In the release qualification on this host, a request from another thread returned as a typed `Interrupted` after 0.10 to 0.13 ms in the interpreter and 0.05 to 0.07 ms in native code across three runs. [Qualification harness](../../crates/fino/tests/runtime_qualification.rs)
