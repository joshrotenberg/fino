#[cfg(unix)]
mod cli_debug;
mod cli_doc;
mod cli_input;
#[cfg(unix)]
mod cli_output;
mod cli_repl;
mod cli_stdout;
mod image;
#[cfg(unix)]
mod local_repl;
#[cfg(all(feature = "mcp", unix))]
mod mcp_serve;
mod project;
mod project_watch;
mod repl_text;
mod test_runner;

#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{
    env,
    error::Error,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicU64, Ordering},
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, Interrupted, LoadedFile, ScriptExit,
    mlua::{self, ErrorContext, Function, Lua, Table, Value},
};

use cli_stdout::stdout;

const USAGE: &str = "\
Usage: fino [-i] FILE [ARG ...]
       fino [-i] [--lang luau] -e SOURCE [ARG ...]
       fino [-i] task FILE NAME [ARG ...]
       fino repl --stdio [--jsonrpc]
       fino debug --stdio
       fino tasks
       fino tasks run NAME [ARG ...]
       fino tasks watch NAME [ARG ...]
       fino test [PATH] [--filter TEXT] [--json]
       fino check [--json] FILE
       fino check [--json] [--lang luau] -e SOURCE
       fino convert [--json] --from lua51|lua54 FILE
       fino build [--bytecode] FILE -o APP
       fino doc [--json] [MODULE | MODULE.NAME]
       fino --mcp COMMAND ...    Enable @fino/mcp for checking or running scripts
       fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL
       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT
       fino --mcp mcp publish [--fs-read] TOOL -o ARTIFACT
       fino --mcp mcp inspect ARTIFACT
       fino --mcp mcp serve-offline --help";

const CHECK_USAGE: &str = "Usage: fino check [--json] FILE
       fino check [--json] [--lang luau] -e SOURCE";
const REPL_USAGE: &str = "Usage: fino repl --stdio [--jsonrpc]";
const DEBUG_USAGE: &str = "Usage: fino debug --stdio";
const BUILD_USAGE: &str = "Usage: fino build [--bytecode] FILE -o APP";
const CONVERT_USAGE: &str = "Usage: fino convert [--json] --from lua51|lua54 FILE";
const TASK_USAGE: &str = "Usage: fino [-i] task FILE NAME [ARG ...]";
const TASKS_USAGE: &str = "Usage: fino tasks\n       fino tasks run NAME [ARG ...]\n       fino tasks watch NAME [ARG ...]";
const TASKS_RUN_USAGE: &str = "Usage: fino tasks run NAME [ARG ...]
       fino tasks -- run {--help|-h} [ARG ...]";
const TASKS_WATCH_USAGE: &str = "Usage: fino tasks watch NAME [ARG ...]
       fino tasks -- watch {--help|-h} [ARG ...]";

const READONLY_HINT: &str = "hint: if the table is a builtin library such as string or table, \
    it is read-only in Fino. Extend a table that falls back to it instead: \
    local text = setmetatable({}, {__index = string})";

fn main() -> ExitCode {
    #[cfg(unix)]
    fino::child_guard::enter();
    let status = run_cli();
    #[cfg(unix)]
    fino::child_guard::finish();
    status
}

fn run_cli() -> ExitCode {
    match dispatch(env::args_os().skip(1).collect()) {
        Ok(status) => status,
        Err(e) if cli_stdout::is_closed(&*e) && !terminated() && !interrupted() => {
            ExitCode::from(cli_stdout::CLOSED_STATUS)
        }
        Err(e) => {
            let error = e.downcast_ref::<mlua::Error>();
            if let Some(exit) = error.and_then(ScriptExit::from_error) {
                report_exit(exit);
                return ExitCode::from(exit.status());
            }
            let message = e.to_string();
            let mut stderr = io::stderr().lock();
            let _ = writeln!(stderr, "{message}");
            // Luau cannot say which table it was. The builtin libraries are
            // the read-only tables a script meets without freezing any.
            if message.contains("attempt to modify a readonly table") {
                let _ = writeln!(stderr, "{READONLY_HINT}");
            }
            if terminated() {
                ExitCode::from(143)
            } else if interrupted()
                || error
                    .and_then(mlua::Error::downcast_ref::<Interrupted>)
                    .is_some()
            {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

/// Report a script's exit. Output errors do not change the status it chose.
fn report_exit(exit: &ScriptExit) {
    let _ = stdout().flush();
    if let Some(line) = exit_line(exit) {
        let _ = io::stderr().lock().write_all(&line);
    }
}

/// A script's exit message, ending in a newline.
fn exit_line(exit: &ScriptExit) -> Option<Vec<u8>> {
    let mut line = exit.message()?.to_vec();
    if !line.ends_with(b"\n") {
        line.push(b'\n');
    }
    Some(line)
}

fn dispatch(args: Vec<OsString>) -> Result<ExitCode, Box<dyn Error>> {
    if let Some(payload) = image::payload()? {
        let interactive = take_prompt_request();
        run(Program::Standalone(payload), &args, interactive, false)?;
        return Ok(ExitCode::SUCCESS);
    }

    let (mcp, args) = match args.as_slice() {
        [flag, rest @ ..] if flag == "--mcp" => {
            if !cfg!(feature = "mcp") {
                return Err(
                    "this fino binary was built without MCP support (build with --features mcp)"
                        .into(),
                );
            }
            (true, rest)
        }
        args => (false, args),
    };
    let Some((first, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let namespaces = fino::Namespaces::default()
        .with_lune_fs()
        .with_lune_process();
    match first.to_str() {
        Some("--help" | "-h" | "help") if rest.is_empty() => writeln!(stdout(), "{USAGE}")?,
        Some("--version" | "-V") if rest.is_empty() => {
            writeln!(stdout(), "fino {}", env!("CARGO_PKG_VERSION"))?
        }
        Some("check") => {
            #[cfg(feature = "mcp")]
            let namespaces = if mcp {
                namespaces.with_mcp()
            } else {
                namespaces
            };
            return check(rest, namespaces);
        }
        Some("build" | "convert") if mcp => {
            return Err("MCP is only available for direct script runs".into());
        }
        Some("convert") => convert(rest)?,
        Some("doc") => cli_doc::run(rest)?,
        Some("build") => build(rest, namespaces)?,
        Some("tasks") => project_tasks(rest, mcp)?,
        Some("repl") if rest == ["--stdio"] || rest == ["--stdio", "--jsonrpc"] => {
            #[cfg(unix)]
            local_repl::run(mcp, rest.len() == 2)?;
            #[cfg(not(unix))]
            return Err("the stdio REPL service currently requires Unix".into());
        }
        Some("repl") if requests_help(rest) => writeln!(stdout(), "{REPL_USAGE}")?,
        // Other forms historically run a local source entry named `repl`.
        Some("repl") if !is_source_entry(Path::new(first)) => return Err(REPL_USAGE.into()),
        Some("debug") if rest == ["--stdio"] => {
            #[cfg(unix)]
            cli_debug::run(mcp)?;
            #[cfg(not(unix))]
            return Err("the stdio debugger currently requires Unix".into());
        }
        Some("debug") if requests_help(rest) => writeln!(stdout(), "{DEBUG_USAGE}")?,
        Some("debug") if !is_source_entry(Path::new(first)) => return Err(DEBUG_USAGE.into()),
        Some("test") => return test_runner::run(rest, mcp),
        Some("mcp") if mcp => {
            #[cfg(all(feature = "mcp", unix))]
            mcp_serve::run(rest)?;
            #[cfg(not(all(feature = "mcp", unix)))]
            return Err("MCP server commands require Unix and a build with --features mcp".into());
        }
        Some("-i") => run_source(rest, true, mcp)?,
        _ => run_source(args, false, mcp)?,
    }
    Ok(ExitCode::SUCCESS)
}

/// Whether `FINO_REPL` asks a built app for the prompt. Every argument belongs
/// to the script. The variable is removed, so that neither the script nor a
/// built app that it starts gets it.
fn take_prompt_request() -> bool {
    const NAME: &str = "FINO_REPL";
    let Some(value) = env::var_os(NAME) else {
        return false;
    };
    // SAFETY: only `child_guard::enter` and `image::payload` have run, and
    // neither starts a thread.
    unsafe { env::remove_var(NAME) };
    !value.is_empty() && value != "0"
}

fn requests_help(args: &[OsString]) -> bool {
    matches!(args, [flag] if flag == "--help" || flag == "-h")
}

fn is_source_entry(path: &Path) -> bool {
    let Ok(target) = path.canonicalize() else {
        return false;
    };
    if !matches!(
        target.extension().and_then(OsStr::to_str),
        Some("luau" | "lua" | "taro")
    ) {
        return false;
    }
    target.metadata().is_ok_and(|metadata| {
        let kind = metadata.file_type();
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            // The source loader can also read named pipes and devices.
            kind.is_file() || kind.is_fifo() || kind.is_char_device() || kind.is_block_device()
        }
        #[cfg(not(unix))]
        kind.is_file()
    })
}

fn convert(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if let [flag] = args
        && (flag == "--help" || flag == "-h")
    {
        writeln!(stdout(), "{CONVERT_USAGE}")?;
        return Ok(());
    }
    #[cfg(not(feature = "lua-conversion"))]
    return Err("Lua conversion requires a build with --features lua-conversion".into());

    #[cfg(feature = "lua-conversion")]
    {
        let (json, args) = match args {
            [flag, rest @ ..] if flag == "--json" => (true, rest),
            _ => (false, args),
        };
        let [flag, dialect, input] = args else {
            return Err(CONVERT_USAGE.into());
        };
        if flag != "--from" {
            return Err(CONVERT_USAGE.into());
        }
        let dialect = dialect.to_str().ok_or("expected lua51 or lua54")?.parse()?;
        let path = Path::new(input);
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let converted =
            fino::lua_conversion::convert_module(&path.to_string_lossy(), &source, dialect)
                .map_err(|error| {
                    let before = source.get(..error.span.start).unwrap_or(&source);
                    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
                    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                    format!("{}:{line}:{column}: {error}", path.display())
                })?;
        let mut stdout = stdout();
        if json {
            serde_json::to_writer(&mut stdout, &converted)?;
            writeln!(stdout)?;
        } else {
            stdout.write_all(converted.luau.as_bytes())?;
        }
        Ok(())
    }
}

fn check(args: &[OsString], namespaces: fino::Namespaces) -> Result<ExitCode, Box<dyn Error>> {
    let (json, args) = match args {
        [flag, rest @ ..] if flag == "--json" => (true, rest),
        _ => (false, args),
    };
    if requests_help(args) {
        writeln!(stdout(), "{CHECK_USAGE}")?;
        return Ok(ExitCode::SUCCESS);
    }
    let report = if args.first().is_some_and(|arg| is_inline_flag(arg)) {
        let (language, source, argv) = inline_args(args, CHECK_USAGE)?;
        if !argv.is_empty() {
            return Err(CHECK_USAGE.into());
        }
        if !json {
            fino::check_inline_with_namespaces(language, source, namespaces)?;
            return Ok(ExitCode::SUCCESS);
        }
        fino::check_inline_report(language, source, namespaces)
    } else {
        let [file] = args else {
            return Err(CHECK_USAGE.into());
        };
        let path = Path::new(file);
        if !json {
            fino::check_file_with_namespaces(path, namespaces)?;
            return Ok(ExitCode::SUCCESS);
        }
        fino::check_file_report(path, namespaces)
    };
    let mut stdout = stdout();
    serde_json::to_writer(&mut stdout, &report)?;
    writeln!(stdout)?;
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn build(args: &[OsString], namespaces: fino::Namespaces) -> Result<(), Box<dyn Error>> {
    if let [flag] = args
        && (flag == "--help" || flag == "-h")
    {
        writeln!(stdout(), "{BUILD_USAGE}")?;
        return Ok(());
    }
    let (bytecode, args) = match args.split_first() {
        Some((flag, rest)) if flag == "--bytecode" => (true, rest),
        _ => (false, args),
    };
    let [entry, flag, output] = args else {
        return Err(BUILD_USAGE.into());
    };
    if flag != "-o" {
        return Err(BUILD_USAGE.into());
    }
    let bundle = fino::bundle::build_with_namespaces(Path::new(entry), bytecode, namespaces)?;
    image::write(Path::new(output), &bundle.payload, &bundle.inputs)
}

enum Program<'a> {
    File(&'a Path, Option<&'a OsStr>),
    Inline(InlineLanguage, &'a str),
    Standalone(&'static [u8]),
}

fn is_inline_flag(arg: &OsStr) -> bool {
    arg == "-e" || arg == "--lang"
}

fn inline_args<'a>(
    args: &'a [OsString],
    usage: &'static str,
) -> Result<(InlineLanguage, &'a str, &'a [OsString]), Box<dyn Error>> {
    let (language, args) = match args {
        [flag, value, rest @ ..] if flag == "--lang" => {
            let language = match value.to_str() {
                Some("luau") => InlineLanguage::Luau,
                _ => return Err("expected --lang luau".into()),
            };
            (language, rest)
        }
        _ => (InlineLanguage::Luau, args),
    };
    match args {
        [flag, source, rest @ ..] if flag == "-e" => Ok((
            language,
            source.to_str().ok_or("inline source must be UTF-8")?,
            rest,
        )),
        _ => Err(usage.into()),
    }
}

fn run_source(args: &[OsString], interactive: bool, mcp: bool) -> Result<(), Box<dyn Error>> {
    let (entry, rest) = args.split_first().ok_or(USAGE)?;
    if is_inline_flag(entry) {
        let (language, text, argv) = inline_args(args, USAGE)?;
        return run(Program::Inline(language, text), argv, interactive, mcp);
    }
    let (path, task, args) = if entry == "task" {
        if requests_help(rest) {
            writeln!(stdout(), "{TASK_USAGE}")?;
            return Ok(());
        }
        let [file, task, argv @ ..] = rest else {
            return Err(TASK_USAGE.into());
        };
        (Path::new(file), Some(task.as_os_str()), argv)
    } else {
        let path = Path::new(entry);
        if entry.as_encoded_bytes().starts_with(b"-") && !is_source_entry(path) {
            let option = project::escape_line(&entry.to_string_lossy());
            return Err(format!("unknown option: {option}").into());
        }
        (path, None, rest)
    };
    run(Program::File(path, task), args, interactive, mcp)
}

fn run(
    program: Program<'_>,
    args: &[OsString],
    interactive: bool,
    mcp: bool,
) -> Result<(), Box<dyn Error>> {
    with_runtime(interactive, |lua, interrupt| {
        fino::use_prebuilt_standard_modules(lua);
        if !interactive && !matches!(program, Program::Inline(..)) {
            install_batch_print(lua)?;
        }
        let input = cli_input::Input::new(interrupt.clone());
        let ctx = cli_context(lua, interrupt, Some(&input), mcp)?;
        run_in_vm(
            lua,
            interrupt,
            program,
            args,
            interactive.then_some(&input),
            ctx,
        )
    })
}

/// Installs the batch printer in a VM that compiles to native code.
fn install_batch_print(lua: &Lua) -> mlua::Result<()> {
    // The printer is a few lines of Luau around a host call. Compiling them
    // to native code costs each start about 0.2 ms and returns nothing.
    lua.enable_jit(false);
    let installed = cli_repl::install_batch_print(lua);
    lua.enable_jit(true);
    installed
}

fn with_runtime(
    interactive: bool,
    execute: impl FnOnce(&Lua, &InterruptHandle) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let interrupt = cli_interrupt()?;
    with_vm(interactive, &interrupt, |lua| execute(lua, &interrupt))
}

fn with_vm<T>(
    interactive: bool,
    interrupt: &InterruptHandle,
    execute: impl FnOnce(&Lua) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let lua = Lua::new();
    lua.set_compiler(fino::standard_module_compiler());
    fino::freeze_builtins(&lua)?;
    fino::shorten_caught_errors(&lua)?;
    if interactive {
        cli_repl::install_print(&lua)?;
    }
    interrupt.install_vm_hook(&lua);
    execute(&lua)
}

/// A second SIGTERM ends Fino at once if it comes this much later. Tools like
/// `timeout` signal a process and then its group, which is one request.
#[cfg(unix)]
const TERMINATE_AGAIN_MS: u64 = 1_000;

/// When SIGTERM first arrived, in milliseconds after `cli_interrupt`, plus one.
static TERMINATED: AtomicU64 = AtomicU64::new(0);

/// Whether SIGTERM arrived. Fino then ends once the current operation has
/// cleaned up, also where Ctrl-C returns to a prompt.
fn terminated() -> bool {
    TERMINATED.load(Ordering::Relaxed) != 0
}

/// Record SIGTERM. Returns whether it repeats an earlier one that has not
/// ended Fino. Safe to call from a signal handler.
#[cfg(unix)]
fn note_termination(elapsed: Duration) -> bool {
    let now = elapsed.as_millis() as u64 + 1;
    match TERMINATED.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed) {
        Ok(_) => false,
        Err(first) => now.saturating_sub(first) >= TERMINATE_AGAIN_MS,
    }
}

/// A SIGINT this soon after the first one of an operation is the same request
/// sent twice, as `timeout -s INT` and a wrapper that forwards signals do.
#[cfg(unix)]
const INTERRUPT_REPEAT_MS: u64 = 100;

/// When Ctrl-C first arrived, in milliseconds after `cli_interrupt`, plus one.
static INTERRUPTED: AtomicU64 = AtomicU64::new(0);

/// Whether Ctrl-C arrived, in the current evaluation at a prompt. The status
/// is then 130, whatever error the script ended with.
fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed) != 0
}

/// Forget a Ctrl-C that a prompt has returned from, so it does not make the
/// first one of the next evaluation final.
fn clear_interrupted() {
    INTERRUPTED.store(0, Ordering::Relaxed);
}

/// What a SIGINT is to the operation that is running.
#[cfg(unix)]
#[derive(Debug, PartialEq)]
enum CtrlC {
    First,
    /// The first one sent again.
    Repeat,
    Final,
}

/// `requested` says whether the operation is interrupted already, and `first`
/// and `now` are times as `INTERRUPTED` records them. A recorded `first`
/// counts also while the handler that recorded it has yet to post the
/// request. A requested operation with a `first` of zero was interrupted by
/// something other than Ctrl-C.
#[cfg(unix)]
fn classify(requested: bool, first: u64, now: u64) -> CtrlC {
    if first == 0 && !requested {
        CtrlC::First
    } else if first != 0 && now.saturating_sub(first) < INTERRUPT_REPEAT_MS {
        CtrlC::Repeat
    } else {
        CtrlC::Final
    }
}

/// Record `now` as the time of a first Ctrl-C, in place of the time a handler
/// read. Of the handlers that read the same time, one succeeds.
#[cfg(unix)]
fn claim(record: &AtomicU64, read: u64, now: u64) -> bool {
    record
        .compare_exchange(read, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
}

/// The first Ctrl-C of an operation can be caught. A later one is final.
/// Safe to call from a signal handler.
#[cfg(unix)]
fn note_interrupt(handle: &InterruptHandle, elapsed: Duration) {
    let now = elapsed.as_millis() as u64 + 1;
    // In this order: the time is recorded before the request, so a handler
    // that finds the operation requested also finds the time, also when
    // another thread handles the signal before it.
    let requested = handle.is_requested();
    let first = INTERRUPTED.load(Ordering::Relaxed);
    match classify(requested, first, now) {
        CtrlC::First => {
            // Recorded before the VM is woken, so a script that fails at once
            // still ends with this status. A handler that loses the claim has
            // the same Ctrl-C as the one that won.
            if claim(&INTERRUPTED, first, now) {
                #[cfg(test)]
                tests::between_record_and_request();
                if !handle.request() {
                    signal_hook::low_level::exit(130);
                }
            }
        }
        CtrlC::Repeat => {}
        CtrlC::Final => {
            if first == 0 {
                INTERRUPTED.store(now, Ordering::Relaxed);
            }
            if !handle.request_end() {
                signal_hook::low_level::exit(130);
            }
        }
    }
}

/// Whether the parent process had this one ignore SIGTERM.
#[cfg(unix)]
fn ignores_sigterm() -> bool {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: only queries the disposition, and reads it after a success.
    unsafe {
        libc::sigaction(libc::SIGTERM, std::ptr::null(), action.as_mut_ptr()) == 0
            && action.assume_init().sa_sigaction == libc::SIG_IGN
    }
}

/// The one path for SIGINT and SIGTERM. Both interrupt the running operation,
/// so its scopes release their resources and stop their children. With no
/// operation there is nothing to release. A script can go on after one Ctrl-C,
/// not after a later one or after SIGTERM. A second SIGTERM ends Fino even in
/// a native call that does not return.
fn cli_interrupt() -> Result<InterruptHandle, Box<dyn Error>> {
    let interrupt = InterruptHandle::default();
    #[cfg(unix)]
    {
        use signal_hook::{consts, low_level};

        let started = Instant::now();
        let handle = interrupt.clone();
        // SAFETY: the handler only touches lock-free atomics, reads the
        // monotonic clock or exits the process.
        unsafe {
            low_level::register(consts::SIGINT, move || {
                note_interrupt(&handle, started.elapsed())
            })
        }?;
        let handle = interrupt.clone();
        if !ignores_sigterm() {
            // SAFETY: as above, and it reads the monotonic clock. The guard
            // stops the children if this exits.
            unsafe {
                low_level::register(consts::SIGTERM, move || {
                    let again = note_termination(started.elapsed());
                    if again || !handle.request_end() {
                        low_level::exit(143);
                    }
                })
            }?;
        }
    }
    Ok(interrupt)
}

fn run_in_vm(
    lua: &Lua,
    interrupt: &InterruptHandle,
    program: Program<'_>,
    args: &[OsString],
    input: Option<&cli_input::Input>,
    ctx: Table,
) -> Result<(), Box<dyn Error>> {
    let argv = arguments(lua, args)?;
    let (path, task, file, environment) = match program {
        Program::File(path, task) => {
            let file = interrupt.run(|| {
                if let Some(name) = task {
                    load_task_file(lua, path, name).map(Some)
                } else {
                    fino::load_file_for_run(lua, path, &ctx, &argv)
                }
            })?;
            (path.to_owned(), task, file, None)
        }
        Program::Inline(language, text) => {
            let chunk = interrupt.run(|| fino::load_inline(lua, language, text))?;
            let environment = chunk
                .environment()
                .ok_or_else(|| mlua::Error::runtime("inline chunk is missing its environment"))?;
            (
                PathBuf::from("<eval>"),
                None,
                Some(LoadedFile {
                    entry: Entry::Script(chunk),
                    print_result: true,
                }),
                Some(environment),
            )
        }
        Program::Standalone(payload) => {
            // SAFETY: this resource comes from the running native image. The
            // builder pairs bytecode with the very runner that compiled it.
            let (name, file, environment) = interrupt
                .run(|| unsafe { fino::bundle::load_entry_for_run(lua, payload, &ctx, &argv) })?;
            (PathBuf::from(name), None, file, Some(environment))
        }
    };
    let (function, exports, print_result) = match file {
        Some(file) => {
            let (function, exports) = entry_function(lua, &path, file.entry, task)?;
            (Some(function), exports, file.print_result)
        }
        None => (None, None, false),
    };
    if let Some(input) = input {
        let workspace = match function {
            Some(function) => {
                interrupt.run(|| fino::call::<Value>(lua, &function, (&ctx, &argv)))?
            }
            None => Value::Nil,
        };
        let exports = exports.map_or_else(|| lua.create_table(), Ok)?;
        let mut repl = match environment {
            Some(env) => fino::Repl::in_environment(lua, env, exports, workspace, ctx, argv)?,
            None => fino::Repl::new(lua, &path, exports, workspace, ctx, argv)?,
        };
        cli_repl::run(&mut repl, input, interrupt)?;
        return Ok(());
    }
    let Some(function) = function else {
        return Ok(());
    };
    if print_result {
        cli_repl::install_print(lua)?;
        let tostring: Function = lua.globals().get("tostring")?;
        let text = interrupt.run(|| {
            let value: Value = fino::call(lua, &function, (ctx, argv))?;
            interrupt.check()?;
            if value.is_nil() {
                return Ok(None);
            }
            tostring.call::<mlua::LuaString>(value).map(Some)
        })?;
        if let Some(text) = text {
            let mut stdout = stdout();
            stdout.write_all(&text.as_bytes())?;
            writeln!(stdout)?;
            stdout.flush()?;
        }
    } else {
        interrupt.run(|| fino::call::<()>(lua, &function, (ctx, argv)))?;
    }
    Ok(())
}

fn project_tasks(args: &[OsString], mcp: bool) -> Result<(), Box<dyn Error>> {
    // The parent form leaves a task named `--` and all its arguments unambiguous.
    let (literal_help, args) = match args {
        [separator, _, name, ..] if separator == "--" && (name == "--help" || name == "-h") => {
            (true, &args[1..])
        }
        _ => (false, args),
    };
    let command = match args {
        [] => None,
        args if requests_help(args) => {
            writeln!(stdout(), "{TASKS_USAGE}")?;
            return Ok(());
        }
        [command, rest @ ..] if command == "run" || command == "watch" => {
            let watch = command == "watch";
            let usage = if watch {
                TASKS_WATCH_USAGE
            } else {
                TASKS_RUN_USAGE
            };
            if !literal_help && requests_help(rest) {
                writeln!(stdout(), "{usage}")?;
                return Ok(());
            }
            let (name, argv) = match rest {
                [name, argv @ ..] if !name.is_empty() => (name, argv),
                _ => return Err(usage.into()),
            };
            Some((
                watch,
                name.to_str().ok_or("project task names must be UTF-8")?,
                argv,
            ))
        }
        _ => return Err(TASKS_USAGE.into()),
    };
    let project = project::Project::discover(&env::current_dir()?)?;
    let Some((watch, selected, argv)) = command else {
        let mut out = stdout();
        for (name, task) in &project.tasks {
            match &task.description {
                Some(description) => {
                    writeln!(out, "{name}\t{}", project::escape_line(description))?;
                }
                None => writeln!(out, "{name}")?,
            }
        }
        return Ok(());
    };
    let plan = project_plan(&project, selected, argv)?;
    env::set_current_dir(project.root())
        .map_err(|error| format!("{}: {error}", project.root().display()))?;

    let interrupt = cli_interrupt()?;
    if !watch {
        return run_project_plan(&interrupt, plan, selected, argv, mcp);
    }

    // Keep one interrupt operation alive through both idle periods and task
    // runs. A fresh VM per run makes require see the latest on-disk modules.
    interrupt.run::<()>(|| {
        let watcher = project_watch::Watch::new(&project)?;
        loop {
            interrupt.check()?;
            let result = project.reload().map_err(Into::into).and_then(|updated| {
                let plan = project_plan(&updated, selected, argv)?;
                run_project_plan(&interrupt, plan, selected, argv, mcp)
            });
            interrupt.check()?;
            if let Err(error) = result {
                if cli_stdout::is_closed(&*error) {
                    // No later run can print either.
                    return Err(cli_stdout::closed());
                }
                match error
                    .downcast_ref::<mlua::Error>()
                    .and_then(ScriptExit::from_error)
                {
                    Some(exit) => {
                        report_exit(exit);
                    }
                    None => writeln!(io::stderr().lock(), "{error}")?,
                }
            }
            watcher.wait(&interrupt)?;
        }
    })?;
    Ok(())
}

fn project_plan<'a>(
    project: &'a project::Project,
    selected: &str,
    argv: &[OsString],
) -> Result<Vec<(&'a str, &'a project::Task)>, Box<dyn Error>> {
    let plan = project.plan(selected)?;
    if project.tasks[selected].file.is_none() && !argv.is_empty() {
        return Err(format!("project task group {selected:?} takes no arguments").into());
    }
    Ok(plan)
}

fn run_project_plan(
    interrupt: &InterruptHandle,
    plan: Vec<(&str, &project::Task)>,
    selected: &str,
    argv: &[OsString],
    mcp: bool,
) -> Result<(), Box<dyn Error>> {
    with_vm(false, interrupt, |lua| {
        fino::use_prebuilt_standard_modules(lua);
        install_batch_print(lua)?;
        let input = cli_input::Input::new(interrupt.clone());
        let ctx = cli_context(lua, interrupt, Some(&input), mcp)?;
        interrupt.run(|| {
            for (name, task) in plan {
                interrupt.check()?;
                let Some(file) = &task.file else { continue };
                let select = task.task.as_deref().map(OsStr::new);
                let args = if name == selected { argv } else { &[] };
                let execute = || {
                    let argv = arguments(lua, args)?;
                    let loaded = if let Some(name) = select {
                        Some(load_task_file(lua, file, name)?)
                    } else {
                        fino::load_file_for_run(lua, file, &ctx, &argv)?
                    };
                    // A plain script that returned nothing has already run.
                    let Some(loaded) = loaded else { return Ok(()) };
                    let (function, _) = entry_function(lua, file, loaded.entry, select)?;
                    fino::call::<()>(lua, &function, (&ctx, argv))
                };
                let result = execute();
                match interrupt.take_exit() {
                    // Status 0 completes this task. The tasks that depend on it still run.
                    Some(exit) if exit.status() == 0 => {
                        report_exit(&exit);
                    }
                    Some(exit) => return Err(mlua::Error::external(exit)),
                    None => result.with_context(|_| format!("project task {name:?}"))?,
                }
            }
            Ok(())
        })?;
        Ok(())
    })
}

fn cli_context(
    lua: &Lua,
    interrupt: &InterruptHandle,
    input: Option<&cli_input::Input>,
    #[cfg_attr(not(feature = "mcp"), allow(unused_variables))] mcp: bool,
) -> mlua::Result<Table> {
    let ctx = fino::standard_context(lua, interrupt.clone())?;
    fino::install_lune_process(lua, &ctx.raw_get::<Table>("process")?)?;
    if let Some(path) = env::var_os("FINO_HTTP_CA_FILE") {
        std::fs::read(&path)
            .map_err(mlua::Error::external)
            .and_then(|pem| fino::install_http_with_ca(lua, &ctx, &pem))
            .with_context(|_| format!("load FINO_HTTP_CA_FILE {path:?}"))?;
    } else {
        fino::install_http(lua, &ctx)?;
    }
    if let Some(path) = env::var_os("FINO_TCP_CA_FILE") {
        std::fs::read(&path)
            .map_err(mlua::Error::external)
            .and_then(|pem| fino::install_tcp_with_ca(lua, &ctx, &pem))
            .with_context(|_| format!("load FINO_TCP_CA_FILE {path:?}"))?;
    } else {
        fino::install_tcp(lua, &ctx)?;
    }
    let filesystem = fino::disk_filesystem(lua)?;
    fino::install_lune_fs(lua, &filesystem)?;
    ctx.raw_set("fs", filesystem)?;
    ctx.raw_set("path", fino::native_paths(lua)?)?;
    let io = fino::standard_io(lua)?;
    cli_stdout::install(lua, &io)?;
    if let Some(input) = input {
        input.install(lua, &io)?;
    }
    ctx.raw_set("io", io)?;
    let environment = fino::environment(lua, |name| env::var_os(name))?;
    environment.raw_set(
        "names",
        lua.create_function(|lua, ()| {
            let mut names = Vec::new();
            for (name, _) in env::vars_os() {
                let name = name.into_string().map_err(|_| {
                    mlua::Error::runtime("env.names: environment contains a non-UTF-8 name")
                })?;
                // Windows stores per-drive working directories as entries like =C:.
                if cfg!(windows)
                    && matches!(name.as_bytes(), [b'=', b'A'..=b'Z' | b'a'..=b'z', b':'])
                {
                    continue;
                }
                names.push(name);
            }
            lua.create_sequence_from(names)
        })?,
    )?;
    ctx.raw_set("env", environment)?;
    #[cfg(feature = "sqlite")]
    fino::sqlite::install(lua, &ctx)?;
    #[cfg(feature = "mcp")]
    if mcp {
        fino::mcp::install(lua, &ctx, interrupt.clone())?;
    }
    Ok(ctx)
}

fn arguments(lua: &Lua, args: &[OsString]) -> mlua::Result<Table> {
    let argv = lua.create_table_with_capacity(args.len(), 0)?;
    for (index, arg) in args.iter().enumerate() {
        argv.raw_set(index + 1, lua.create_string(arg.as_encoded_bytes())?)?;
    }
    Ok(argv)
}

fn load_task_file(lua: &Lua, path: &Path, name: &OsStr) -> mlua::Result<LoadedFile> {
    fino::load_file_for_task(lua, path)?.ok_or_else(|| {
        mlua::Error::runtime(format!(
            "{}: no task {name:?}, because the file returned nothing. \
             Return a table with a `tasks` table from it, or run it without a task name \
             (in fino.toml, remove `task`)",
            path.display()
        ))
    })
}

fn entry_function(
    lua: &Lua,
    path: &Path,
    entry: Entry,
    task: Option<&OsStr>,
) -> mlua::Result<(Function, Option<Table>)> {
    match entry {
        Entry::Script(chunk) => {
            if task.is_some() {
                return Err(mlua::Error::runtime(format!(
                    "{}: top-level Luau scripts do not export named tasks",
                    path.display()
                )));
            }
            Ok((chunk, None))
        }
        Entry::Module(exports) => {
            let (table, name) = match task {
                Some(name) => {
                    let tasks = exports.raw_get::<Value>("tasks")?;
                    // Preserve the existing conversion error for a missing export.
                    if !tasks.is_nil() && !tasks.is_table() {
                        return Err(mlua::Error::runtime(format!(
                            "{}: expected a tasks table, got {}",
                            path.display(),
                            tasks.type_name()
                        )));
                    }
                    (lua.unpack::<Table>(tasks)?, name)
                }
                None => (exports.clone(), OsStr::new("main")),
            };
            let key = lua.create_string(name.as_encoded_bytes())?;
            let function = table.raw_get::<Option<Function>>(key)?.ok_or_else(|| {
                mlua::Error::runtime(format!("{}: missing function {:?}", path.display(), name))
            })?;
            Ok((function, Some(exports)))
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;

    thread_local! {
        static BETWEEN: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    /// Runs what a test placed between a first Ctrl-C's record and its request.
    pub(super) fn between_record_and_request() {
        if let Some(run) = BETWEEN.take() {
            run();
        }
    }

    // The only test that uses `INTERRUPTED`, which is one for the process.
    #[test]
    fn a_second_ctrl_c_is_final_before_the_first_is_posted() {
        let interrupt = InterruptHandle::default();
        let lua = Lua::new();
        interrupt.install_vm_hook(&lua);
        let went_on = Rc::new(Cell::new(false));
        let press = lua
            .create_function({
                let interrupt = interrupt.clone();
                move |_, ()| {
                    let second = interrupt.clone();
                    BETWEEN.set(Some(Box::new(move || {
                        note_interrupt(&second, Duration::from_millis(150));
                    })));
                    note_interrupt(&interrupt, Duration::ZERO);
                    Ok(())
                }
            })
            .unwrap();
        let mark = lua
            .create_function({
                let went_on = went_on.clone();
                move |_, ()| {
                    went_on.set(true);
                    Ok(())
                }
            })
            .unwrap();
        lua.globals().set("press", press).unwrap();
        lua.globals().set("mark", mark).unwrap();
        clear_interrupted();
        let ended = interrupt.run(|| {
            // One Ctrl-C is caught by the `pcall`. A final one is raised again at
            // the loop after it.
            lua.load("pcall(function() press() for _ = 1, 9 do end end) for _ = 1, 9 do end mark()")
                .exec()
        });
        clear_interrupted();
        assert!(ended.is_err());
        assert!(!went_on.get(), "a loop that catches both went on");
    }

    #[test]
    fn a_ctrl_c_is_final_from_100_ms_after_the_first() {
        assert_eq!(classify(false, 0, 1), CtrlC::First);
        // Recorded and not yet posted: a later one is final all the same.
        assert_eq!(classify(false, 1, 5000), CtrlC::Final);
        assert_eq!(classify(false, 1, 101), CtrlC::Final);
        // Recorded by a handler that has not posted the request yet.
        assert_eq!(classify(false, 1, 1), CtrlC::Repeat);
        assert_eq!(classify(false, 1, 100), CtrlC::Repeat);
        assert_eq!(classify(true, 1, 1), CtrlC::Repeat);
        assert_eq!(classify(true, 1, 100), CtrlC::Repeat);
        assert_eq!(classify(true, 1, 101), CtrlC::Final);
        // A handler that read the clock before the first one recorded it.
        assert_eq!(classify(true, 7, 6), CtrlC::Repeat);
        assert_eq!(classify(true, 0, 1), CtrlC::Final);
    }

    #[test]
    fn one_of_two_handlers_that_read_the_same_time_claims_a_ctrl_c() {
        let record = AtomicU64::new(0);
        assert!(claim(&record, 0, 5));
        assert!(!claim(&record, 0, 6));
        assert_eq!(record.load(Ordering::Relaxed), 5);
    }
}
