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

Keep the runtime hook for the measured baseline. An on-demand hook is worth investigating separately. The locked mlua one-shot handle takes a mutex to arm, whereas Fino's signal handler calls an atomics-only request path. A candidate also needs to deliver an active deadline while Luau is busy and allow a caught deadline to be delivered again. The two control hooks in this experiment cannot provide Fino's cancellation semantics. [Fino interruption](../../crates/fino/src/interrupt.rs) · [mlua one-shot handle](https://docs.rs/mlua/0.12.3/src/mlua/luau/interrupt.rs.html)

## Reproduce

Use a codegen-capable release host, Python 3 and a fresh output path. Run from the repository root. The optional Luau 0.748 compiler emits the matching bytecode dumps. Without it the driver still measures times and samples actual frames. [Upstream compiler release](https://github.com/luau-lang/luau/releases/tag/0.748)

```sh
export CARGO_TARGET_DIR="$(mktemp -d)/target"
cargo build --locked --release -p fino --bin fino --example native_loop_probe
out="$(mktemp -d)/native-loop"
python3 research/native-loop/bench.py \
  --fino "$CARGO_TARGET_DIR/release/fino" \
  --probe "$CARGO_TARGET_DIR/release/examples/native_loop_probe" \
  --out "$out" --compiler /path/to/luau-compile
FINO_QUALIFICATION_REPORT="$out/qualification.json" \
  cargo test --locked --release -p fino --test runtime_qualification
cargo test --locked --release -p fino --test input --test shared_deadline --test unix_process
cargo test --locked --release -p fino --lib interrupt::
```

The driver generates both Luau sources per call shape. Each fresh process takes three warmups and nine timed samples using `os.clock()`, checking the checksum `1000001000000` after every call. It rotates the starting case across seven rounds and takes the median of the seven process medians. The driver requires interpreted frames for every JIT-off table trial and native frames for every JIT-on table trial. Every paired frame sample in the embedded variants was stable, including warmups. The saved report includes each process median and SHA-256 hashes of the generated sources, release executables and disassembler. [Measured report](macos-arm64-120b00d.json)

The measured Fino runtime was `120b00db668402c65e2bd9b707a18ff60be6e613`, version 0.1.0, default features. The host ran macOS 27.2.1 (26B131) arm64, Rust 1.100.1 (20ddd0171), Cargo 1.100.1, Apple clang 21.0.0 and Python 3.13.0. Cargo.lock SHA-256 was `76fa0e6b71505153e5cc927db4e64b4ce6dd704cba77b9e8633644f1319f50a1`. It pinned mlua 0.12.3, mlua-sys 0.14.0 and luau0-src 0.24.1+luau748.

The existing release qualification observed interpreter and native frames, delivered a host request as typed `Interrupted` in both and evaluated `return 7` on each same VM afterward. The request-to-result samples were 0.146 and 0.044 ms, respectively. The Unix process, input, shared deadline and six interrupt unit tests passed. An additional interactive PTY run sent Ctrl-C after a ready marker in each billion-iteration call shape and read `workspace.quantity == 17` on the next evaluation in the same CLI. [Qualification harness](../../crates/fino/tests/runtime_qualification.rs)
