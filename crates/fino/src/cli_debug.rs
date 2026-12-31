mod vm;
mod wire;

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use fino::{
    InterruptHandle, Interrupted, ScriptExit,
    mlua::{self, Lua, Table, Thread, Value, chunk::Compiler},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value as Json, json};

use self::{
    vm::{MAX_SKIPPED_SITES, Outcome, SkippedBreakpoints, SkippedNotice, Stop},
    wire::{Request, Wire},
};

const THREAD: u32 = 1;
const FRAME: u32 = 1;
const LOCALS: u32 = 1;

fn threads(active: bool) -> Json {
    if active {
        json!({"threads": [{"id": THREAD, "name": "main"}]})
    } else {
        json!({"threads": []})
    }
}

struct Running<'a>(&'a AtomicBool);

impl<'a> Running<'a> {
    fn new(state: &'a AtomicBool) -> Self {
        state.store(true, Ordering::Release);
        Self(state)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Launch {
    program: PathBuf,
    cwd: Option<PathBuf>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    no_debug: bool,
}

#[derive(Deserialize)]
struct Source {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceBreakpoint {
    line: i32,
    condition: Option<String>,
    hit_condition: Option<String>,
    log_message: Option<String>,
}

#[derive(Deserialize)]
struct SetBreakpoints {
    source: Source,
    #[serde(default)]
    breakpoints: Vec<SourceBreakpoint>,
}

struct Breakpoint {
    line: i32,
    id: u64,
}

struct Target {
    thread: Thread,
    print_result: bool,
}

struct Session<'a> {
    lua: &'a Lua,
    ctx: Table,
    wire: Wire,
    interrupt: &'a InterruptHandle,
    closed: &'a AtomicBool,
    running: &'a AtomicBool,
    initialized: bool,
    configured: bool,
    started: bool,
    launch: Option<Launch>,
    breakpoints: BTreeMap<PathBuf, Vec<Breakpoint>>,
    next_breakpoint: u64,
    paused: Option<(Target, Stop)>,
}

fn decode<T: DeserializeOwned>(request: &Request) -> Result<T, String> {
    T::deserialize(&request.arguments).map_err(|error| error.to_string())
}

impl Session<'_> {
    fn configure_breakpoints(&mut self, config: SetBreakpoints) -> Result<Json, String> {
        if config.breakpoints.iter().any(|bp| bp.line <= 0) {
            return Err("breakpoint lines must be positive".into());
        }
        if config.breakpoints.iter().any(|bp| {
            bp.condition.is_some() || bp.hit_condition.is_some() || bp.log_message.is_some()
        }) {
            return Err("use plain line breakpoints".into());
        }
        if !config.source.path.is_absolute() {
            return Err("breakpoint source paths must be absolute".into());
        }
        let source = config
            .source
            .path
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let pending: Vec<_> = config
            .breakpoints
            .into_iter()
            .map(|bp| {
                self.next_breakpoint += 1;
                Breakpoint {
                    line: bp.line,
                    id: self.next_breakpoint,
                }
            })
            .collect();
        let reply: Vec<_> = pending
            .iter()
            .map(|bp| {
                json!({
                    "id": bp.id, "line": bp.line, "verified": false, "reason": "pending",
                })
            })
            .collect();
        self.breakpoints.insert(source, pending);
        Ok(json!({"breakpoints": reply}))
    }

    fn queue_launch(&mut self, launch: Launch) -> Result<Json, String> {
        if launch.no_debug {
            return Err("debug launch requires noDebug to be false".into());
        }
        self.launch = Some(launch);
        Ok(Json::Null)
    }

    fn request(&mut self, request: &Request) -> Result<bool, Box<dyn Error>> {
        let args = &request.arguments;
        let result = match request.command.as_str() {
            "disconnect" => {
                self.paused.take();
                self.wire.reply(request, Ok(Json::Null))?;
                return Ok(false);
            }
            "initialize" if !self.initialized => {
                if args["linesStartAt1"] == false || args["columnsStartAt1"] == false
                    || args["pathFormat"] == "uri"
                {
                    self.wire.reply(request, Err("use one-based positions and filesystem paths"))?;
                    return Ok(true);
                }
                self.initialized = true;
                self.wire.reply(request, Ok(json!({"supportsConfigurationDoneRequest": true})))?;
                self.wire.event("initialized", Json::Null)?;
                return Ok(true);
            }
            _ if !self.initialized => Err("initialize the debugger first".into()),
            "launch" if !self.started && self.launch.is_none() => {
                decode(request).and_then(|launch| self.queue_launch(launch))
            }
            "setBreakpoints" if !self.started => {
                decode(request).and_then(|config| self.configure_breakpoints(config))
            }
            "configurationDone" if !self.started => {
                self.configured = true;
                Ok(Json::Null)
            }
            "setExceptionBreakpoints" if args["filters"].as_array().is_some_and(Vec::is_empty) => {
                Ok(json!({"breakpoints": []}))
            }
            "threads" => Ok(threads(self.paused.is_some())),
            "stackTrace" if args["threadId"] == THREAD => self.paused.as_ref().map_or_else(
                || Err("the debuggee is not stopped".into()),
                |(_, stop)| Ok(json!({
                    "totalFrames": 1,
                    "stackFrames": [{
                        "id": FRAME, "name": stop.name, "line": stop.line, "column": 1,
                        "source": {"path": stop.source.strip_prefix('@').unwrap_or(&stop.source)},
                    }],
                })),
            ),
            "scopes" if self.paused.is_some() && args["frameId"] == FRAME => Ok(json!({
                "scopes": [{
                    "name": "Locals", "presentationHint": "locals",
                    "variablesReference": LOCALS, "expensive": false,
                }],
            })),
            "variables" if args["variablesReference"] == LOCALS => self.paused.as_ref().map_or_else(
                || Err("the debuggee is not stopped".into()),
                |(_, stop)| Ok(json!({"variables": stop.locals})),
            ),
            "continue" if self.paused.is_some() && args["threadId"] == THREAD => {
                let (target, _) = self.paused.take().unwrap();
                self.wire.reply(request, Ok(json!({"allThreadsContinued": true})))?;
                self.wire.event("continued", json!({"threadId": THREAD, "allThreadsContinued": true}))?;
                let outcome = self.step(&target, (), true);
                self.finish_step(target, outcome)?;
                return Ok(true);
            }
            _ => Err(format!("unsupported DAP request or session state: {}", request.command)),
        };
        match result {
            Ok(body) => self.wire.reply(request, Ok(body))?,
            Err(message) => self.wire.reply(request, Err(&message))?,
        }
        if self.configured
            && let Some(launch) = self.launch.take()
        {
            self.started = true;
            if let Err(error) = self.start(launch) {
                match error
                    .downcast_ref::<mlua::Error>()
                    .and_then(ScriptExit::from_error)
                {
                    Some(exit) => self.script_exit(exit)?,
                    None => self.fail(&error.to_string())?,
                }
            }
        }
        Ok(true)
    }

    fn start(&mut self, launch: Launch) -> Result<(), Box<dyn Error>> {
        if let Some(cwd) = launch.cwd {
            std::env::set_current_dir(cwd)?;
        }
        let breakpoints = std::mem::take(&mut self.breakpoints);
        let wire = self.wire.clone();
        fino::set_file_chunk_hook(
            self.lua,
            Some(Arc::new(move |lua, path, chunk| {
                if let Some(pending) = breakpoints.get(path) {
                    for bp in pending {
                        let actual = vm::breakpoint(lua, chunk, bp.line)?;
                        let line = if actual > 0 { actual } else { bp.line };
                        wire.event(
                            "breakpoint",
                            json!({
                                "reason": "changed",
                                "breakpoint": {
                                    "id": bp.id, "verified": actual > 0, "line": line,
                                    "source": {"path": path.to_string_lossy()},
                                },
                            }),
                        )?;
                    }
                }
                Ok(())
            })),
        )?;

        let args: Vec<OsString> = launch.args.into_iter().map(OsString::from).collect();
        let args = super::arguments(self.lua, &args)?;
        let started = {
            let _running = Running::new(self.running);
            self.interrupt.run(|| {
                self.check_connection()?;
                let program = &launch.program;
                let Some(file) = fino::load_file_for_run(self.lua, program, &self.ctx, &args)?
                else {
                    return Ok(None);
                };
                let (entry, _) = super::entry_function(self.lua, program, file.entry, None)?;
                let target = Target {
                    thread: self.lua.create_thread(entry)?,
                    print_result: file.print_result,
                };
                let outcome = vm::resume(self.lua, &target.thread, (&self.ctx, &args), false)?;
                Ok(Some((target, outcome)))
            })?
        };
        match started {
            Some((target, outcome)) => self.finish_step(target, Ok(outcome))?,
            // A plain script that returned nothing has already run.
            None => self.exit(0)?,
        }
        Ok(())
    }

    fn check_connection(&self) -> mlua::Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(mlua::Error::external(Interrupted));
        }
        Ok(())
    }

    fn step(
        &self,
        target: &Target,
        args: impl mlua::IntoLuaMulti,
        continuing: bool,
    ) -> mlua::Result<Outcome> {
        let _running = Running::new(self.running);
        self.interrupt.run(|| {
            self.check_connection()?;
            vm::resume(self.lua, &target.thread, args, continuing)
        })
    }

    fn finish_step(&mut self, target: Target, outcome: mlua::Result<Outcome>) -> mlua::Result<()> {
        if let Err(error) = &outcome
            && let Some(exit) = ScriptExit::from_error(error)
        {
            self.script_exit(exit)?;
            return Ok(());
        }
        match outcome.unwrap_or_else(|error| Outcome::Failed(error.to_string())) {
            Outcome::Stopped(stop) => {
                self.report_skipped_breakpoints()?;
                self.paused = Some((target, stop));
                self.wire.event(
                    "stopped",
                    json!({
                        "reason": "breakpoint", "threadId": THREAD, "allThreadsStopped": true,
                    }),
                )?;
            }
            Outcome::Complete(result) => {
                if target.print_result
                    && !result.is_nil()
                    && let Err(error) = self.print_result(result)
                {
                    self.fail(&error.to_string())?;
                    return Ok(());
                }
                self.exit(0)?;
            }
            Outcome::Failed(error) => self.fail(&error)?,
        }
        Ok(())
    }

    fn print_result(&self, result: Value) -> mlua::Result<()> {
        let _running = Running::new(self.running);
        let text = self.interrupt.run(|| {
            self.check_connection()?;
            let tostring: mlua::Function = self.lua.globals().get("tostring")?;
            tostring.call::<mlua::LuaString>(result)
        })?;
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(b'\n');
        self.wire.output("stdout", &bytes)?;
        Ok(())
    }

    fn fail(&self, error: &str) -> io::Result<()> {
        self.wire
            .output("stderr", format!("{error}\n").as_bytes())?;
        self.exit(1)
    }

    fn script_exit(&self, exit: &ScriptExit) -> io::Result<()> {
        if let Some(line) = super::exit_line(exit) {
            self.wire.output("stderr", &line)?;
        }
        self.exit(exit.status().into())
    }

    fn report_skipped_breakpoints(&self) -> io::Result<()> {
        for notice in SkippedBreakpoints::take_pending(self.lua) {
            let body = match notice {
                SkippedNotice::Hit { path, line, reason } => json!({
                    "category": "console", "source": {"path": path}, "line": line,
                    "output": format!("Skipped breakpoint at {path}:{line}: {reason}.\n"),
                }),
                SkippedNotice::LimitReached => json!({
                    "category": "console",
                    "output": format!("Further skipped breakpoint notices are suppressed for this launch after {MAX_SKIPPED_SITES} distinct sites.\n"),
                }),
            };
            self.wire.event("output", body)?;
        }
        Ok(())
    }

    fn exit(&self, status: u32) -> io::Result<()> {
        self.report_skipped_breakpoints()?;
        self.wire.event("exited", json!({"exitCode": status}))?;
        self.wire.event("terminated", Json::Null)
    }
}

pub(super) fn run(mcp: bool) -> Result<(), Box<dyn Error>> {
    let output = super::cli_output::reserve_stdout()?;
    let interrupt = super::cli_interrupt()?;
    super::with_vm(false, &interrupt, |lua| {
        lua.enable_jit(false);
        lua.set_compiler(Compiler::new().set_type_info_level(1).set_debug_level(2));
        let wire = Wire::new(output);
        lua.set_app_data(SkippedBreakpoints::default());
        let inbox = wire::input(interrupt.clone(), wire.clone())?;
        let input = super::cli_input::Input::new(interrupt.clone());
        let ctx = super::cli_context(lua, &interrupt, Some(&input), mcp)?;
        let events = wire.clone();
        super::cli_output::install_output(lua, &ctx, move |stream, bytes| {
            events.output(stream, bytes)
        })?;
        let mut session = Session {
            lua,
            ctx,
            wire,
            interrupt: &interrupt,
            closed: &inbox.closed,
            running: &inbox.running,
            initialized: false,
            configured: false,
            started: false,
            launch: None,
            breakpoints: BTreeMap::new(),
            next_breakpoint: 0,
            paused: None,
        };
        for request in inbox.requests {
            let more = session.request(&request)?;
            if super::terminated() {
                return Err(mlua::Error::external(Interrupted).into());
            }
            if !more {
                break;
            }
        }
        inbox
            .reader
            .join()
            .map_err(|_| io::Error::other("DAP reader panicked"))??;
        Ok(())
    })
}
