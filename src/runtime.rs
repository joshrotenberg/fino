use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;

use crate::{Diagnostic, DiagnosticError, InterruptHandle, Interrupted, Output, ReplObject};
use mlua::thread::ThreadStatus;
use mlua::{AnyUserData, Function, HookTriggers, Lua, MultiValue, Table, Thread, Value};

/// Source language for a script chunk; independent of the interactive frontend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptLanguage {
    Fennel,
    Lua,
}

impl ScriptLanguage {
    fn for_path(path: &Path) -> mlua::Result<Self> {
        match path.extension().and_then(|s| s.to_str()) {
            Some("lua") => Ok(Self::Lua),
            Some("fnl") | None => Ok(Self::Fennel),
            _ => Err(mlua::Error::external(
                "cannot infer script language: use .fnl, .lua, an extensionless path, or --language fennel|lua",
            )),
        }
    }
}

/// One Lua VM, shared by scripts, host bindings, and its interactive session.
/// Own it on the evaluator thread. Only the output/interrupt handles are intended
/// for background threads. Run one evaluation at a time; do not reenter from host
/// callbacks. The runtime installs no signal handlers or terminal services.
pub struct Runtime {
    lua: Lua,
    repl: Table,
    diagnostics: Table,
    modules: Table,
    interrupt: InterruptHandle,
    output: Output,
    object_types: RefCell<HashSet<TypeId>>,
}

impl Runtime {
    pub fn new() -> mlua::Result<Self> {
        let lua = Lua::new();
        let compiler_env = lua.create_table()?;
        let compiler_globals = lua.create_table()?;
        compiler_globals.set("__index", lua.globals())?;
        compiler_env.set_metatable(Some(compiler_globals))?;
        let compiler_debug = lua.create_table()?;
        compiler_debug.set("traceback", crate::diagnostic::macro_traceback(&lua)?)?;
        compiler_env.set("debug", compiler_debug)?;
        let fennel: Table = lua
            .load(include_str!("../vendor/fennel-1.6.1.lua"))
            .set_environment(compiler_env)
            .set_name("@<fennel>")
            .eval()?;
        lua.register_module("fennel", fennel.clone())?;
        let searcher_options = lua.create_table()?;
        // Module functions should retain their own help metadata, including
        // after reload; aliases keep metadata attached to their actual value.
        searcher_options.set("useMetadata", true)?;
        fennel
            .get::<Function>("install")?
            .call::<()>(searcher_options)?;
        let diagnostics: Table = lua
            .load(include_str!("../lua/diagnostics.lua"))
            .set_name("@<diagnostics>")
            .eval()?;
        diagnostics.set("stack", crate::diagnostic::stack_reader(&lua)?)?;
        diagnostics.set("function_info", crate::diagnostic::function_reader(&lua)?)?;
        diagnostics.set("display_line", crate::diagnostic::source_renderer(&lua)?)?;
        lua.register_module("repl.diagnostics", diagnostics.clone())?;
        let modules: Table = lua
            .load(include_str!("../lua/modules.lua"))
            .set_name("@<modules>")
            .eval()?;
        lua.register_module("repl.modules", modules.clone())?;
        let repl: Table = lua
            .load(include_str!("../lua/repl.lua"))
            .set_name("@<repl-support>")
            .eval()?;
        lua.register_module("repl", repl.clone())?;
        let interrupt = InterruptHandle::default();
        let hook = interrupt.clone();
        lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(1000),
            move |_, _| hook.hook(),
        )?;
        let requested = interrupt.clone();
        repl.set(
            "interrupted",
            lua.create_function(move |_, ()| Ok(requested.is_requested()))?,
        )?;
        let output = Output::default();
        let emit = output.clone();
        repl.set(
            "emit",
            lua.create_function(move |_, message: String| {
                emit.emit(message).map_err(mlua::Error::external)
            })?,
        )?;
        lua.load("repl.doc(repl.emit, {args={'message'}, doc='Enqueue a line of application output. May fail if the output queue is full or detached.'})").exec()?;
        crate::process::install(&lua, interrupt.clone())?;
        crate::fs::install(&lua, interrupt.clone())?;
        crate::cli::install(&lua)?;
        crate::json::install(&lua)?;
        crate::toml_codec::install(&lua)?;
        Ok(Self {
            lua,
            repl,
            diagnostics,
            modules,
            interrupt,
            output,
            object_types: RefCell::default(),
        })
    }

    /// Register application functions, modules, and userdata using mlua directly.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    pub(crate) fn configure_module_roots(
        &self,
        paths: &[std::path::PathBuf],
        macro_paths: &[std::path::PathBuf],
    ) -> mlua::Result<()> {
        let paths = self
            .lua
            .create_sequence_from(paths.iter().map(|p| p.to_string_lossy().into_owned()))?;
        let macros = self
            .lua
            .create_sequence_from(macro_paths.iter().map(|p| p.to_string_lossy().into_owned()))?;
        self.modules
            .get::<Function>("configure_roots")?
            .call((paths, macros))
    }

    pub(crate) fn run_task(
        &self,
        module: &str,
        export: &str,
        label: &str,
        args: &[String],
    ) -> mlua::Result<MultiValue> {
        let _operation = self.interrupt.enter();
        let arguments = self.task_arguments(label, args)?;
        let result = self
            .modules
            .get::<Function>("run_task")?
            .call((module, export, arguments, label))?;
        self.script_result(result)
    }

    pub(crate) fn run_function(
        &self,
        function: &Function,
        label: &str,
        args: &[String],
    ) -> mlua::Result<MultiValue> {
        let _operation = self.interrupt.enter();
        let arguments = self.task_arguments(label, args)?;
        let result = self.modules.get::<Function>("run_function")?.call((
            function.clone(),
            arguments,
            label,
        ))?;
        self.script_result(result)
    }

    fn task_arguments(&self, label: &str, args: &[String]) -> mlua::Result<Table> {
        let arguments = self.lua.create_sequence_from(args.iter().cloned())?;
        arguments.set("n", args.len())?;
        // Like script varargs, task parameters retain the invocation snapshot
        // even if a module initializer mutates the ordinary global arg table.
        let global_args = self.lua.create_sequence_from(args.iter().cloned())?;
        global_args.set(0, label)?;
        global_args.set("n", args.len())?;
        self.lua.globals().set("arg", global_args)?;
        Ok(arguments)
    }

    /// Clone a thread-safe cancellation handle. A request acknowledges an active
    /// operation, not its termination; native callbacks must call `check`.
    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.interrupt.clone()
    }
    /// Clone the application-output route; retain its connection to keep a sink
    /// attached. `terminal::run` owns its sink while running.
    pub fn output(&self) -> Output {
        self.output.clone()
    }

    /// Describe an existing mlua userdata type, including instances created
    /// directly through `lua()`. Repeated registration of the same type is inert.
    pub fn register_object_type<T: ReplObject>(&self) -> mlua::Result<()> {
        let id = TypeId::of::<T>();
        if self.object_types.borrow().contains(&id) {
            return Ok(());
        }
        let spec = T::TYPE.table(&self.lua)?;
        spec.set(
            "test",
            self.lua.create_function(|_, value: Value| {
                Ok(matches!(value, Value::UserData(ref object) if object.is::<T>()))
            })?,
        )?;
        spec.set(
            "summary",
            self.lua
                .create_function(|_, object: AnyUserData| object.borrow::<T>()?.summary())?,
        )?;
        spec.set(
            "inspect",
            self.lua
                .create_function(|lua, object: AnyUserData| object.borrow::<T>()?.inspect(lua))?,
        )?;
        self.repl
            .get::<Function>("_register_object_type")?
            .call::<()>(spec)?;
        self.object_types.borrow_mut().insert(id);
        Ok(())
    }

    /// Create real userdata with the type's REPL description installed once.
    pub fn create_object<T: ReplObject>(&self, value: T) -> mlua::Result<AnyUserData> {
        self.register_object_type::<T>()?;
        self.lua.create_userdata(value)
    }

    /// Run a .fnl, .lua or extensionless (Fennel) file with `arg[0]`, `arg[1..]`,
    /// and varargs populated. Other suffixes require `run_file_with_language`.
    /// REPL startup files are deliberately not loaded here.
    /// Returns actual Lua values, preserving nil/false/arity, without printing
    /// them. Chunk locals/macros stay private; globals/module caches are shared.
    /// Errors/interruption retain prior effects. Do not call during a live session.
    /// During execution, require/macro imports search beside the resolved script
    /// target before normal file paths. The root unwinds afterward; caches remain.
    /// Fennel function argument lists/docstrings remain attached to live function
    /// values for help after execution, including aliases and returned closures.
    pub fn run_file(&self, path: &Path, args: &[String]) -> mlua::Result<MultiValue> {
        self.run_file_with_language(path, ScriptLanguage::for_path(path)?, args)
    }

    /// Run a file in an explicit language, overriding its suffix. Does not infer
    /// language from a shebang, change cwd, or require executable permissions.
    pub fn run_file_with_language(
        &self,
        path: &Path,
        language: ScriptLanguage,
        args: &[String],
    ) -> mlua::Result<MultiValue> {
        let _operation = self.interrupt.enter();
        let source = std::fs::read(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        let resolved = std::fs::canonicalize(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        self.run_source_in(
            &source,
            &path.to_string_lossy(),
            language,
            args,
            resolved.parent(),
        )
    }

    /// Execute one complete script chunk from bytes, using `name` for diagnostic
    /// locations and `arg[0]`. No input stream, terminal, or init files are read.
    /// Preserves the run_file scope/returns/error/interrupt semantics. Shebangs
    /// are stripped while retaining their newline in both languages. Lua permits
    /// byte strings. The caller supplies stdin/inline source and owns any I/O.
    /// A source name is only a label, not a file-backed import root.
    pub fn run_source(
        &self,
        source: &[u8],
        name: &str,
        language: ScriptLanguage,
        args: &[String],
    ) -> mlua::Result<MultiValue> {
        self.run_source_in(source, name, language, args, None)
    }

    /// Compile a script without executing its runtime body or loading REPL init.
    /// Uses run_file's language inference and resolved file root for macro imports.
    /// Fennel macros/imports/eval-compiler DO execute during compilation; their
    /// effects and caches persist, including on error/interruption. Not a sandbox
    /// or a recursive check of ordinary runtime require dependencies.
    /// Call outside a live session, with one evaluator owner as for run_file.
    pub fn check_file(&self, path: &Path) -> mlua::Result<()> {
        self.check_file_with_language(path, ScriptLanguage::for_path(path)?)
    }

    /// Check a file in an explicit language, overriding its suffix.
    pub fn check_file_with_language(
        &self,
        path: &Path,
        language: ScriptLanguage,
    ) -> mlua::Result<()> {
        let _operation = self.interrupt.enter();
        let source = std::fs::read(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        let resolved = std::fs::canonicalize(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        self.check_source_in(
            &source,
            &path.to_string_lossy(),
            language,
            resolved.parent(),
        )
    }

    /// Check a complete source chunk, using name only for diagnostics (no file
    /// root). Preserves shebang lines and Lua byte strings. Does not read input,
    /// set arg, execute the script's runtime body, or enter a REPL. Like check_file, Fennel
    /// compilation executes compile-time code and validates known host globals;
    /// arg is accepted as a runner-provided global. Prior effects are retained.
    pub fn check_source(
        &self,
        source: &[u8],
        name: &str,
        language: ScriptLanguage,
    ) -> mlua::Result<()> {
        self.check_source_in(source, name, language, None)
    }

    /// Compile a Fennel file to Lua source bytes, regardless of filename suffix.
    /// Uses the resolved script target's root for macro imports, then unwinds it.
    /// Does not execute the runtime body, load startup, set arg, or bundle runtime
    /// require dependencies. Output targets this runtime's Lua 5.4. Macros and
    /// other compile-time code execute, with effects/caches retained on failure.
    /// Compiler I/O remains host-owned; no process streams are redirected here.
    /// Call outside a live session, with one evaluator owner as for check_file.
    pub fn compile_file(&self, path: &Path) -> mlua::Result<Vec<u8>> {
        let _operation = self.interrupt.enter();
        let source = std::fs::read(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        let resolved = std::fs::canonicalize(path)
            .map_err(|err| mlua::Error::external(format!("script {}: {err}", path.display())))?;
        self.compile_source_in(&source, &path.to_string_lossy(), resolved.parent())
    }

    /// Compile complete Fennel source to Lua bytes without calling its runtime
    /// body. Name is a diagnostic label, not an import root. Preserves shebang
    /// coordinates and exact emitted bytes; no input/frontend/output sink is owned.
    /// Uses check_source's strict host globals plus arg and compile-time semantics.
    pub fn compile_source(&self, source: &[u8], name: &str) -> mlua::Result<Vec<u8>> {
        self.compile_source_in(source, name, None)
    }

    fn compile_source_in(
        &self,
        source: &[u8],
        name: &str,
        root: Option<&Path>,
    ) -> mlua::Result<Vec<u8>> {
        let _operation = self.interrupt.enter();
        let opts = self.lua.create_table()?;
        opts.set("filename", name)?;
        opts.set("global-mangle", false)?;
        opts.set("error-pinpoint", false)?;
        let result = self.modules.get::<Function>("compile_fennel")?.call((
            root.map(|path| path.to_string_lossy().into_owned()),
            self.lua.create_string(script_source(source))?,
            opts,
        ))?;
        let values = self.script_result(result)?;
        let Some(Value::String(code)) = values.front() else {
            return Err(mlua::Error::external("invalid compiler output"));
        };
        Ok(code.as_bytes().to_vec())
    }

    fn check_source_in(
        &self,
        source: &[u8],
        name: &str,
        language: ScriptLanguage,
        root: Option<&Path>,
    ) -> mlua::Result<()> {
        let _operation = self.interrupt.enter();
        let source = self.lua.create_string(script_source(source))?;
        let result = match language {
            ScriptLanguage::Lua => self
                .diagnostics
                .get::<Function>("check_lua")?
                .call((source, name)),
            ScriptLanguage::Fennel => {
                let opts = self.lua.create_table()?;
                opts.set("filename", name)?;
                opts.set("global-mangle", false)?;
                opts.set("error-pinpoint", false)?;
                self.modules.get::<Function>("check_fennel")?.call((
                    root.map(|path| path.to_string_lossy().into_owned()),
                    source,
                    opts,
                ))
            }
        }?;
        self.script_result(result).map(|_| ())
    }

    fn run_source_in(
        &self,
        source: &[u8],
        name: &str,
        language: ScriptLanguage,
        args: &[String],
        root: Option<&Path>,
    ) -> mlua::Result<MultiValue> {
        let _operation = self.interrupt.enter();
        let root = root.map(|path| path.to_string_lossy().into_owned());
        let arguments = self.lua.create_sequence_from(args.iter().cloned())?;
        arguments.set(0, name)?;
        self.lua.globals().set("arg", arguments)?;
        let varargs = MultiValue::from_vec(
            args.iter()
                .map(|s| self.lua.create_string(s).map(Value::String))
                .collect::<mlua::Result<_>>()?,
        );
        // Both string loaders use the same source/coordinate policy, including
        // inline/stdin chunks. A shebang without a newline is an empty program.
        let source = script_source(source);
        let result: MultiValue = match language {
            ScriptLanguage::Lua => self.modules.get::<Function>("run_lua")?.call((
                root,
                self.lua.create_string(source)?,
                name,
                varargs,
            )),
            ScriptLanguage::Fennel => {
                let opts = self.lua.create_table()?;
                opts.set("filename", name)?;
                opts.set("global-mangle", false)?;
                opts.set("error-pinpoint", false)?;
                // Match the REPL and module loader: attach the pinned compiler's
                // metadata to actual function values, not a second help registry.
                opts.set("useMetadata", true)?;
                self.modules.get::<Function>("run_fennel")?.call((
                    root,
                    self.lua.create_string(source)?,
                    opts,
                    varargs,
                ))
            }
        }?;
        self.script_result(result)
    }

    fn script_result(&self, mut result: MultiValue) -> mlua::Result<MultiValue> {
        if matches!(result.pop_front(), Some(Value::Boolean(true))) {
            return Ok(result);
        }
        let Some(Value::Table(error)) = result.pop_front() else {
            return Err(mlua::Error::external("invalid script diagnostic"));
        };
        if self.interrupt.is_requested() {
            return Err(mlua::Error::external(Interrupted));
        }
        Err(mlua::Error::external(DiagnosticError {
            kind: error.get("kind")?,
            message: error.get::<mlua::LuaString>("message")?.to_string_lossy(),
            diagnostic: Diagnostic::from_table(&error.get("diagnostic")?)?,
        }))
    }

    /// Admit one Fennel session in this VM. Start it with Continue, then obey its
    /// Read/output boundaries. Drain EOF to Finished before creating another;
    /// dropping a suspended/failed session requires a fresh Runtime for retry.
    pub fn session(&self) -> mlua::Result<Session> {
        let state: Table = self.repl.get::<Function>("new_session")?.call(())?;
        let thread = self.lua.create_thread(state.get::<Function>("runner")?)?;
        Ok(Session {
            thread,
            state,
            repl: self.repl.clone(),
            diagnostics: self.diagnostics.clone(),
            phase: Cell::new(Phase::New),
            interrupt: self.interrupt.clone(),
        })
    }
}

// Strip a shebang without changing subsequent source coordinates.
fn script_source(source: &[u8]) -> &[u8] {
    if source.starts_with(b"#!") {
        source
            .iter()
            .position(|b| *b == b'\n')
            .map(|i| &source[i..])
            .unwrap_or(b"")
    } else {
        source
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    /// Supply newline-terminated Source, CancelInput, or Eof. Depth zero means
    /// the previous input has finished; positive depth requests continuation.
    Read { depth: usize },
    /// Already rendered values, possibly empty; resume with Continue. Live first
    /// results remain available inside the session through `(v n)`.
    Values(Vec<String>),
    /// Explicitly requested, already formatted output. The host chooses whether
    /// to page or write it, then resumes with Continue. No terminal I/O occurs here.
    Page(String),
    /// A recoverable language error; resume with Continue to reach Read.
    Error {
        kind: String,
        message: String,
        diagnostic: Diagnostic,
    },
    /// Normal end. Do not advance this Session again.
    Finished,
}

pub enum Submission<'a> {
    Continue,
    Source(&'a str),
    Eof,
    CancelInput,
}

/// A language session independent of terminal I/O; also useful for editor hosts.
/// It holds Lua handles, without borrowing Runtime in Rust's type system. Keep
/// the owning Runtime alive and drive the session on that same thread. Dropping
/// it neither evaluates pending code nor finishes the VM's admitted session.
pub struct Session {
    thread: Thread,
    state: Table,
    repl: Table,
    diagnostics: Table,
    phase: Cell<Phase>,
    interrupt: InterruptHandle,
}

#[derive(Clone, Copy)]
enum Phase {
    New,
    Read,
    Resume,
    Finished,
}

impl Session {
    /// Start/resume output with Continue; submit source/EOF only after Read.
    /// `Ok(Event::Error)` is recoverable. An Err during VM resumption/event decoding
    /// ends this driver: use a fresh Runtime. Invalid phase submissions are
    /// rejected before resumption and do not themselves consume input.
    pub fn advance(&self, input: Submission<'_>) -> mlua::Result<Event> {
        if !matches!(
            (self.phase.get(), &input),
            (Phase::New | Phase::Resume, Submission::Continue)
                | (
                    Phase::Read,
                    Submission::Source(_) | Submission::CancelInput | Submission::Eof
                )
        ) {
            return Err(mlua::Error::external(
                "resume output with Continue; submit source/EOF only after Read",
            ));
        }
        let _operation = self.interrupt.enter();
        let result = match input {
            Submission::Source(source) => self.thread.resume(source),
            Submission::CancelInput => self.thread.resume(false),
            Submission::Continue | Submission::Eof => self.thread.resume(()),
        };
        let (token, tag, data): (Value, Option<String>, Value) = match result {
            Ok(event) => event,
            Err(error) => {
                self.phase.set(Phase::Finished);
                return Err(error);
            }
        };
        if self.thread.status() == ThreadStatus::Finished {
            self.phase.set(Phase::Finished);
            return Ok(Event::Finished);
        }
        let expected: Table = self.state.get("event_token")?;
        if !matches!(token, Value::Table(ref token) if token.to_pointer() == expected.to_pointer())
        {
            self.phase.set(Phase::Finished);
            return Err(mlua::Error::external(
                "unexpected yield from Fennel evaluator",
            ));
        }
        let event = match (tag.as_deref(), data) {
            (Some("read"), Value::Integer(depth)) => Ok(Event::Read {
                depth: depth as usize,
            }),
            (Some("values"), Value::Table(values)) => Ok(Event::Values(
                values.sequence_values().collect::<mlua::Result<_>>()?,
            )),
            (Some("page"), Value::String(text)) => Ok(Event::Page(text.to_string_lossy())),
            (Some("error"), Value::Table(error)) => Ok(Event::Error {
                kind: error.get("kind")?,
                message: error.get::<mlua::LuaString>("message")?.to_string_lossy(),
                diagnostic: error
                    .get::<Option<Table>>("diagnostic")?
                    .as_ref()
                    .map(Diagnostic::from_table)
                    .transpose()?
                    .unwrap_or_default(),
            }),
            _ => Err(mlua::Error::external("unexpected Fennel session event")),
        };
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                self.phase.set(Phase::Finished);
                return Err(error);
            }
        };
        self.phase.set(if matches!(event, Event::Read { .. }) {
            Phase::Read
        } else {
            Phase::Resume
        });
        Ok(event)
    }

    pub fn next_result(&self) -> mlua::Result<usize> {
        self.state.get("next_result")
    }

    /// Control numbered-result retention (not evaluation/explicit print output).
    /// Useful while feeding startup forms through the ordinary session boundary.
    pub fn recording(&self, enabled: bool) -> mlua::Result<()> {
        self.state.set("record", enabled)
    }

    /// Set the next input's source name after the initial Read. Restore `<repl>`
    /// after file input so subsequent errors name the interactive input correctly.
    pub fn filename(&self, filename: &str) -> mlua::Result<()> {
        self.state
            .get::<Table>("options")?
            .set("filename", filename)
    }

    pub fn incomplete(&self, source: &str) -> mlua::Result<bool> {
        let _operation = self.interrupt.enter();
        self.repl.get::<Function>("incomplete")?.call(source)
    }

    /// Parse without evaluating; useful for file-oriented source diagnostics.
    pub fn check_source(
        &self,
        source: &str,
        filename: &str,
    ) -> mlua::Result<Option<DiagnosticError>> {
        let _operation = self.interrupt.enter();
        self.diagnostics
            .get::<Function>("check_source")?
            .call::<Option<Table>>((source, filename))?
            .map(|error| {
                Ok(DiagnosticError {
                    kind: error.get("kind")?,
                    message: error.get::<mlua::LuaString>("message")?.to_string_lossy(),
                    diagnostic: Diagnostic::from_table(&error.get("diagnostic")?)?,
                })
            })
            .transpose()
    }

    pub fn complete(&self, fragment: &str, line: &str) -> mlua::Result<Vec<String>> {
        let _operation = self.interrupt.enter();
        let Some(completer) = self.state.get::<Option<Function>>("completer")? else {
            return Ok(Vec::new());
        };
        let values: Table = completer.call((fragment, line))?;
        let mut values: Vec<String> = values.sequence_values().collect::<mlua::Result<_>>()?;
        values.sort();
        values.dedup();
        Ok(values)
    }
}
