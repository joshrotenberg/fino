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
remains open. The next bounded increment qualifies Lester against these same
requirements, starting from its actual source and immutable pin. Its documented
single-file design makes it a source-review lead. [Lester upstream](https://github.com/edubart/lester)

| Candidate | Evidence | Outcome |
| --- | --- | --- |
| LuaUnit 3.5 | Single pure-Lua file, BSD two-condition license, explicit named instances and NIL output. Actual Fino/ordinary-Lua fixtures below | Reject the unchanged runner for direct-host adoption after diagnostic and native-error identity loss |
| Busted | The reviewed rockspec requires lua_cliargs, luasystem, dkjson, say, luassert, lua-term, penlight and mediator_lua | Larger preparation/dependency surface than the initial project-local caller needs. Retain as a comparison, with engine compatibility unqualified |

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
