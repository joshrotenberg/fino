use std::{
    cell::Cell,
    error::Error,
    fs::File,
    io::{self, Write},
    sync::{Arc, mpsc as sync_mpsc},
    thread,
    time::{Duration, Instant},
};

use fino::{
    DeadlineExceeded, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table, Value},
};
use serde_json::Value as Json;
use tokio::sync::{mpsc, oneshot};
use tower_mcp::{
    CallToolResult, Tool, ToolBuilder,
    context::CancellationToken,
    extract::{Context, RawArgs},
};

use super::{Definition, Entrypoint, TOOL_DEADLINE, read_file};

struct CancelOnDrop {
    cancelled: CancellationToken,
    interrupt: InterruptHandle,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        // Publish cancellation even if the worker has not entered the operation yet.
        self.cancelled.cancel();
        self.interrupt.request();
    }
}

struct Call {
    args: Json,
    reply: oneshot::Sender<CallToolResult>,
    peer: CancellationToken,
    cancelled: CancellationToken,
    interrupt: InterruptHandle,
}

pub(super) fn start<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    entry: Entrypoint<'env>,
    directory: Option<Arc<File>>,
) -> Result<(String, Tool), Box<dyn Error>> {
    let (tx, mut rx) = mpsc::channel::<Call>(8);
    let (loaded, startup) = sync_mpsc::sync_channel(1);
    // Keep the VM and its state on one worker. Different tools can run concurrently.
    thread::Builder::new()
        .name("fino-mcp-tool".to_owned())
        .spawn_scoped(scope, move || {
            let (lua, ctx, definition, handler) = match load(entry, directory) {
                Ok(loaded) => loaded,
                Err(error) => {
                    let _ = loaded.send(Err(error.to_string()));
                    return;
                }
            };
            let deadline = definition.call_deadline();
            if loaded.send(Ok(definition)).is_err() {
                return;
            }
            while let Some(call) = rx.blocking_recv() {
                if !call.reply.is_closed() && !call.cancelled.is_cancelled() {
                    execute(&lua, &ctx, &handler, call, deadline);
                }
            }
        })?;

    let definition = startup.recv()??;
    let name = definition.name.clone();
    let mut builder = ToolBuilder::try_new(definition.name)?
        .description(definition.description)
        .input_schema(definition.input);
    if let Some(output) = definition.output {
        builder = builder.output_schema(output);
    }
    let tool = builder
        .extractor_handler((), move |RawArgs(args): RawArgs, context: Context| {
            let tx = tx.clone();
            async move {
                let peer = context.cancellation_token();
                let cancel = CancelOnDrop {
                    cancelled: CancellationToken::new(),
                    interrupt: InterruptHandle::default(),
                };
                let (reply, response) = oneshot::channel();
                let call = Call {
                    args,
                    reply,
                    peer: peer.clone(),
                    cancelled: cancel.cancelled.clone(),
                    interrupt: cancel.interrupt.clone(),
                };
                let invoke = async {
                    if tx.send(call).await.is_err() {
                        return CallToolResult::error("Fino tool handler is unavailable");
                    }
                    response.await.unwrap_or_else(|_| {
                        CallToolResult::error("Fino tool handler dropped the call")
                    })
                };
                Ok(tokio::select! {
                    biased;
                    _ = peer.cancelled() => CallToolResult::error("tool execution cancelled"),
                    result = invoke => result,
                })
            }
        })
        .build();
    Ok((name, tool))
}

fn load(
    entry: Entrypoint<'_>,
    directory: Option<Arc<File>>,
) -> Result<(Lua, Table, Definition, Function), Box<dyn Error>> {
    let lua = Lua::new();
    super::super::cli_repl::install_batch_print(&lua)?;
    fino::freeze_builtins(&lua)?;
    fino::shorten_caught_errors(&lua)?;
    let ctx = lua.create_table()?;
    if let Some(directory) = directory {
        ctx.raw_set(
            "fs",
            fino::filesystem(&lua, move |name| read_file(&directory, name))?,
        )?;
    }
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let loaded = interrupt.run_until(Instant::now() + TOOL_DEADLINE, || {
        Ok(match entry {
            Entrypoint::Artifact(artifact) => artifact.load(&lua),
            Entrypoint::Source(path) => Definition::read(&lua, &fino::load_module(&lua, path)?),
        })
    });
    interrupt.remove_vm_hook(&lua);
    let (definition, handler) = loaded??;
    Ok((lua, ctx, definition, handler))
}

fn execute(lua: &Lua, ctx: &Table, handler: &Function, call: Call, deadline: Duration) {
    let Call {
        args,
        reply,
        peer,
        cancelled,
        interrupt,
    } = call;
    let check = interrupt.clone();
    let last_delivery = Cell::new(None::<Instant>);
    // Keep checking a sticky cancellation if the tool catches the first error.
    // Leave Luau time to unwind before raising the same error again.
    lua.set_interrupt(move |_| {
        if last_delivery
            .get()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(5))
        {
            return Ok(mlua::VmState::Continue);
        }
        if let Err(error) = check.check() {
            last_delivery.set(Some(Instant::now()));
            return Err(error);
        }
        Ok(mlua::VmState::Continue)
    });
    let result = interrupt.run_until(Instant::now() + deadline, || {
        if cancelled.is_cancelled() || peer.is_cancelled() {
            return Err(mlua::Error::external(Interrupted));
        }
        let result = (|| {
            let args = fino::json_to_luau(lua, args)?;
            let output: Value = handler.call((args, ctx))?;
            let output: Json = serde_json::from_slice(&fino::encode_json(lua, output)?)
                .map_err(mlua::Error::external)?;
            if !output.is_object() {
                return Err(mlua::Error::runtime("tool result must be an object"));
            }
            Ok(output)
        })();
        interrupt.check()?;
        result
    });
    lua.remove_interrupt();
    let result = match fino::restore_builtins(lua).and(result) {
        Ok(value) => CallToolResult::json(value),
        Err(error) if error.downcast_ref::<DeadlineExceeded>().is_some() => {
            CallToolResult::error("tool execution timed out")
        }
        Err(error) if error.downcast_ref::<Interrupted>().is_some() => {
            CallToolResult::error("tool execution cancelled")
        }
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            CallToolResult::error("tool execution failed, see server stderr")
        }
    };
    let _ = reply.send(result);
}
