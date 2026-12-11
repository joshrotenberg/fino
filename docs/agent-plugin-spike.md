# Lua agent wrapper compatibility check

The [Codex and Claude wrapper fixtures](../crates/fino/examples/codex-wrapper-fixture/README.md) verify both pinned wrappers with shared host bindings in Fino’s Luau CLI and a caller-owned Rust VM. The notes below record the earlier Lua 5.4 probe.

The requested backend is `claude-wrapper-lua` / `codex-wrapper-lua`, maintained
in separate checkouts. No wrapper sources were changed, and no model calls ran.
The initial Rust-core adapter was discarded before implementation; there is no
dependency on agent-chat-core and no agent plugin installed in the interpreter.

## Observed on this host

| Check | Claude | Codex |
| --- | --- | --- |
| Load wrapper module in embedded Lua 5.4 | Pass | Pass |
| Construct wrapper client in embedded VM | Fails: `luv` unavailable, C loading disabled | Same |
| Standalone Lua 5.5 + luv + dkjson, real wrapper with fake CLI | Pass | Pass |

The standalone checks used each wrapper's `tests/fake-cli.py` with
`FAKE_PROVIDER=claude|codex` and `FAKE_SCENARIO=success`. Both delivered native
stream events, returned the fixture's Unicode response, completed exactly once,
and left no active libuv handles. The installed luv reported 1.53.0. dkjson was
found through the user's LuaRocks path, not Lua's default path. These are synthetic
integration checks, not authenticated provider qualification.

The embedded check is repeatable without starting a CLI:

```sh
cargo run --locked --example wrappers_probe -- \
  /path/to/claude-wrapper-lua /path/to/codex-wrapper-lua
```

It exits nonzero when module loading or client construction fails. The probe
uses the actual REPL runtime and only adds the supplied checkouts to package.path.

## Resume point

An in-process integration needs a libuv binding compatible with the embedded VM
and an event-loop ownership plan. Merely enabling C module loading does not make
background jobs progress while rustyline blocks. The installed standalone Lua is
5.5; the embedded interpreter is 5.4, so its C modules cannot be assumed compatible.
A separate Lua worker running the existing wrappers is another possible boundary.
Neither approach was implemented during this bounded check.

The inspected v0.1 wrapper public APIs cover one-shot/streaming execution and
cancellation. Their READMEs reserve native sessions, resume, duplex/app-server,
and permission callbacks for later releases. A future adapter should advertise
actual capabilities and preserve native result/error data; a reusable client
configuration must not be presented as a persistent native conversation.

Once that boundary is available, the REPL's existing object metadata can describe
session/job handles without adding provider-specific behavior to the editor.
