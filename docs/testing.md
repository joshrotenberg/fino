# Ordinary Fennel test tasks

TR2-A begins with source qualification for a project-owned test caller. The first
suite will exercise report.summary.count, an existing ordinary Fennel function
used by the reporting command. Cases cover empty input, trailing and missing
newlines, multibyte input and invalid arguments. A deliberately incorrect expected
count must fail, then pass after correcting the assertion.

## Caller and ownership requirements

The proposed example lives under examples/testing with an ordinary suite module,
a reusable test_tools.check function and a thin task presentation function. The
data function accepts explicit named test functions or instances in the qualified
engine's supported representation. It returns one editable result containing
counts and per-case failure data, retaining suite/function identities where
exposed. The engine's source API will determine the precise result contract.

Suite import and execution occur inside task bodies. Listing/help reads task
metadata independently of optional engine files and test execution. Assertions
belong to the reused library. The presentation wrapper owns the success summary
and ordinary status-1 failure. The reusable function returns expected assertion
failure data for direct calls and live inspection.

Engine qualification must establish globals and module-cache effects, explicit
case selection, deterministic order, output ownership, host exit behavior,
assertion failures versus unexpected errors, and actual native interruption with
recovery. The caller owns output configuration and cleanup. Existing runtime
cancellation boundaries govern execution and earlier effects remain available.
An engine that captures an interruption needs a compatible bounded invocation
boundary before adoption. Qualification will choose or reject an engine before
the caller's exact API is implemented.

Delivery uses a project-local pinned pure-Lua source tree with its exact upstream
license and content evidence. The source tree must run from another cwd and in a
relocated ordinary Lua fixture where compatible. A copied Fino binary supplies
the embedded-host proof. Future examples will document explicit dependency files
and preserve the normal Lua loaded/preload cache policy.

## TR2-A qualification checkpoint, November 6

The caller contract and raw-engine evidence are verified. Runner selection
remains open. TR2-B below records the subsequent Lester qualification.

| Candidate | Evidence | Outcome |
| --- | --- | --- |
| LuaUnit 3.5 | Single pure-Lua file, BSD two-condition license, explicit named instances and NIL output. Actual Fino/ordinary-Lua fixtures below | Reject the unchanged runner for direct-host adoption after diagnostic and native-error identity loss |
| Lester 0.1.5 | Single pure-Lua file, MIT, explicit describe/it functions and pattern filtering. Actual fixtures below | Reject the unchanged runner after missing-debug failure reporting, with tracebacks enabled or disabled |
| Busted | The reviewed rockspec requires lua_cliargs, luasystem, dkjson, say, luassert, lua-term, penlight and mediator_lua | Larger preparation/dependency surface than the initial project-local caller needs. Retain as a comparison, with engine compatibility unqualified |
| u-test | Source revision 113259fd238ec1684250da7dd3842e85616608d6 parses global argv on import and calls debug.getinfo while registering ordinary cases | Source-only rejection for this boundary. Runtime behavior remains unqualified |

The Busted comparison uses immutable Git blob
7e6e79c76f42ce8e2d6f67233b125f327f4c13be from its primary repository. Dependencies
were read from that exact rockspec. [Busted rockspec evidence](https://api.github.com/repos/lunarmodules/busted/git/blobs/7e6e79c76f42ce8e2d6f67233b125f327f4c13be)

LuaUnit is pinned at LUAUNIT_V3_5, commit
9678c933e71cb26adcdfa6cf1baceb926398eb48. The original luaunit.lua, LICENSE.txt and
README.rst have SHA-256 and upstream Git blob identities in the manifest. The
qualification probe also pins the manifest's digest. These are immutable baseline
files. Upstream describes a dependency-free single-file library with assertion
and runner APIs. Any future update requires fresh compatibility qualification.
The retained source and notices support reproducible review and relocation.
[Pin and content evidence](../vendor/luaunit/manifest.json), [upstream snapshot](https://github.com/bluebird75/luaunit/tree/9678c933e71cb26adcdfa6cf1baceb926398eb48)

### Actual observations

The raw probe compiles the real report.summary.count module to Lua, copies it and
the pin into an isolated temporary tree, and uses explicit named test functions
with the engine's NIL output. Lua/native search paths point only at copied files
or missing paths. Ambient Lua init/LuaUnit settings are removed. The same five
cases run in Fino's Lua 5.4 and ordinary Lua 5.5. A wrong line-count assertion
fails, then passes after correction in a fresh runner. Empty input, missing and
trailing newlines, multibyte byte counts and invalid text arguments are exercised.
Prior case effects and explicit case order remain visible.

- Import replaces the shared os.exit function. Normal require caching retains
  the module and replacement. Clearing its loaded entry and importing again
  wraps the previous exit function again. Assertion globals remain unexported.
- The no-command-line-parsing entry returns a failure count and allows quiet
  explicit case selection. Its result nodes retain assertion text in ordinary
  Lua. In Fino, a failed assertion becomes an ERROR node with the message
  `error in error handling`. The error handler's debug.traceback call needs the
  unavailable debug global.
- Throwing an original table error loses its identity in both hosts. Ordinary
  Lua stores a rendered string. Fino stores the error-handler failure string.
- Reusing a runner after a completed suite throws on a nil currentClassNode in
  both hosts and leaves its registration active. The raw fixture explicitly
  unregisters that instance and uses a fresh runner for the corrected suite.
- The documented parsing entry captures arg at module import. In a separate
  process, replacing arg afterward still lets the old invalid option print
  usage and exit with native status 255 before any test body or caller cleanup.
- An embedding fixture delivers an actual native Interrupted value through a
  Rust callback. The raw runner converts it into the same error-handler string,
  then executes the next case. A retained reference proves the original typed
  error arrived. A later runtime operation succeeds with earlier effects intact.

The native cancellation result rules out adopting this unchanged runner for the
selected live reusable caller. The caller still needs useful assertion data and
unchanged unexpected/native error propagation. Another engine can supply that
boundary through its supported API, subject to the same actual tests.

Run the offline qualification checks after building Fino

```sh
python3 tests/lua_test_design_probe.py
cargo test --offline --locked --test lua_test_qualification
```

The Python probe deliberately asserts the retained baseline hazards. It belongs
in the full gate as a regression/evidence check. Public caller, task, live REPL,
copied executable and final artifact acceptance remain later TR2 work.

## TR2-B Lester qualification checkpoint, November 6

Lester 0.1.5 is pinned at 334482cba6d7938c7f98ade951017e0d9ee7ecec, the upstream
October 18, 2023 release commit. The original library, MIT license, README and
test suite remain byte-identical. SHA-256/upstream Git blob identities cover all
four files, and the probe pins the manifest digest. Its age and small footprint
are maintenance tradeoffs. The pin supplies a reproducible baseline for future
comparison. [Content evidence](../vendor/lester/manifest.json), [upstream snapshot](https://github.com/edubart/lester/tree/334482cba6d7938c7f98ade951017e0d9ee7ecec)

tests/lester_design_probe.py relocates those files, the real compiled Fennel
summary module and the raw fixture. Eight external processes cover default,
quiet/no-trace, successful exit and failed exit modes in Fino Lua 5.4 and
ordinary Lua 5.5. Ambient init/engine settings and native/checkout search paths
are excluded. Each case mode deliberately fails a line count, then corrects it
with a fresh engine. Explicit order, prior effects, filter selection, disabled
cases, original module caching and fresh private state are checked.

- Import preserves the global environment and the original print/os.exit
  functions. Normal require caching shares the private counters/configuration.
- A passing case runs in Fino. Both default and no-trace failed cases throw on
  debug.getinfo during failure presentation. The no-trace setting only avoids
  the separate debug.traceback handler. describe cleanup is skipped when that
  error escapes, so the corrected proof uses a fresh module instance.
- Ordinary Lua retains the intentional assertion message and runs later cases.
  Fino retains effects through the failing case and aborts its describe block.
- Quiet mode prints progress characters, failure names and summaries. The it
  function returns zero values. report prints aggregate text and returns a
  boolean. Structured per-case failure data and caller-selected output sinks
  would require another boundary.
- With tracebacks disabled, unexpected table/string errors become formatted
  failures in ordinary Lua. The table's tostring handler runs. In Fino these
  paths fail in the same missing-debug reporter.
- Explicit exit ends its owning process with 0 after success and 1 after a
  failure. Caller code after exit stays unexecuted. The reusable caller needs
  to own that presentation/status boundary.

The Rust embedding fixture delivers actual native Interrupted for both traceback
settings. An inner protected call observes the replacement missing-debug string
while retaining a separate reference to the original typed error. Later cases
stay unexecuted and earlier effects remain. An uncaught invocation still becomes
typed Interrupted through Runtime's existing cancellation policy. The next
runtime operation recovers. This distinction is checked directly. Lester's raw
failure-presentation API remains incompatible with the selected reusable caller.

The u-test source comparison used its immutable revision and identified eager
argv handling plus mandatory debug access during registration. The library was
reviewed as a source-only comparison. [Reviewed u-test source](https://github.com/IUdalov/u-test/blob/113259fd238ec1684250da7dd3842e85616608d6/u-test.lua)

Run the offline baseline checks

```sh
python3 tests/lester_design_probe.py
cargo test --offline --locked --test lua_test_qualification
```

## Next bounded source qualification

Review lua-TestMore's lower-level Test.Builder API. Its current primary source
has create/output/failure_output methods, an optional debug branch for failed
assertions and a subtest error path that rethrows the original error after
restoring parent data. Those are concrete source leads for ordinary live test
functions. Its module import also changes stdout/stderr buffering, which needs
an explicit ownership decision and actual proof before adoption. Test.More's
documented global injection makes the lower-level object API the relevant lead.
[Primary project documentation](https://fperrad.frama.io/lua-TestMore/), [reviewed source](https://framagit.org/fperrad/lua-TestMore/-/blob/master/src/Test/Builder.lua)

This review used unpinned primary source. The next increment must first resolve
an immutable revision and license/content tree, then qualify its supported API,
output setup, error/cancellation/cleanup, repeated calls and relocated hosts.
Any necessary compatibility change must be narrowly reviewed and reproducible
against original bytes. Public caller/task implementation follows compatibility
proof. TR2 remains partial.
