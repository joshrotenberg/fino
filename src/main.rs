use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use fino::terminal::{self, Color, Options};
use fino::{
    DiagnosticError, Interrupted, Project, ProjectFile, ProjectFormat, Runtime, ScriptLanguage,
};

const HELP: &str = "\
Fino

Usage: fino [OPTIONS] [SCRIPT|- [ARGS...]]
       fino [OPTIONS] -e CODE [ARGS...]
       fino [OPTIONS] --task NAME [ARGS...]
       fino [--project PATH] --tasks | --task-help NAME

Without a source, starts the Fennel REPL (including piped input).
The script stage runs one chunk, skips REPL init files, and leaves returns unprinted.
Options stop at the script path, -, or -e CODE; remaining arguments belong to it.
.fnl and extensionless paths use Fennel; .lua paths use Lua.
Other suffixes require --language. Stdin and inline code default to Fennel.
--compile always reads Fennel and writes Lua 5.4 source to stdout or -o FILE.

  -                 Read a complete script from stdin until EOF
  -e CODE           Execute inline code; leaves stdin available to the program
  -i                Enter the Fennel REPL after a successful script; expose
                    workspace (first return), script-results (all returns + n)
  --check           Compile the source without executing its runtime body;
                    Fennel compile-time code still runs. Requires a source; no -i
  --compile         Emit Lua source; compiler output goes to stderr (Unix CLI).
                    Requires a source; no -i, --check, or --language lua
  -o, --output FILE  Write --compile output to FILE after success; - means stdout
  --language LANG   fennel or lua; overrides file suffixes too
  --project PATH    Select fino.fnl/fino.toml (or its directory); paths are
                    manifest-relative. Ordinary scripts/REPL opt in explicitly
                    Fennel setup runs for queries; no --check/--compile with it
  --tasks           List nearest project tasks without dispatching task bodies
  --task-help NAME  Show metadata; Fennel config setup runs, TOML stays static
  --task NAME       Call its ordinary function with remaining positional strings;
                    discovers nearest project unless --project was supplied
  --no-init          Skip user/project REPL startup files
  --init FILE        Load an extra Fennel REPL startup file (repeatable)
  --no-history       Disable persistent input history
  --history FILE     Use a specific history file
  --color MODE       auto, always, or never
  -- SCRIPT          End option parsing; use ./- for a file named -
  --version          Show the Fino package version
  -h, --help         Show this help";

enum Script {
    File(PathBuf),
    Stdin,
    Inline(String),
}

enum ProjectQuery {
    List,
    Help(String),
}

fn script_path(path: String) -> Script {
    if path == "-" {
        Script::Stdin
    } else {
        Script::File(PathBuf::from(path))
    }
}

fn main() {
    if let Err(error) = run() {
        // Diagnostics are best effort when the caller has also closed stderr.
        let _ = writeln!(std::io::stderr().lock(), "{error}");
        let interrupted = error
            .downcast_ref::<mlua::Error>()
            .is_some_and(|e| e.downcast_ref::<Interrupted>().is_some());
        std::process::exit(if interrupted { 130 } else { 1 });
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut options = Options::default();
    let mut script = None;
    let mut language = None;
    let mut inspect = false;
    let mut check = false;
    let mut compile = false;
    let mut output = None;
    let mut script_args = Vec::new();
    let mut project_path = None;
    let mut query = None;
    let mut task = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" => {
                write_cli_output(|output| writeln!(output, "fino {}", env!("CARGO_PKG_VERSION")))?;
                return Ok(());
            }
            "--help" | "-h" => {
                write_cli_output(|output| writeln!(output, "{HELP}"))?;
                return Ok(());
            }
            "--no-init" => options.no_init = true,
            "--no-history" => options.no_history = true,
            "-i" => inspect = true,
            "--check" => check = true,
            "--compile" => compile = true,
            "--project" => {
                let path = PathBuf::from(args.next().ok_or("--project needs a path")?);
                if project_path.replace(path).is_some() {
                    return Err("--project may only be specified once".into());
                }
            }
            "--tasks" => {
                if query.replace(ProjectQuery::List).is_some() {
                    return Err("choose only one of --tasks or --task-help".into());
                }
            }
            "--task-help" => {
                let name = args.next().ok_or("--task-help needs a name")?;
                if query.replace(ProjectQuery::Help(name)).is_some() {
                    return Err("choose only one of --tasks or --task-help".into());
                }
            }
            "--task" => {
                task = Some(args.next().ok_or("--task needs a name")?);
                script_args.extend(args);
                break;
            }
            "-o" | "--output" => {
                let path = PathBuf::from(args.next().ok_or("-o/--output needs a path")?);
                if output.replace(path).is_some() {
                    return Err("-o/--output may only be specified once".into());
                }
            }
            "--language" => {
                language = Some(match args.next().as_deref() {
                    Some("fennel") => ScriptLanguage::Fennel,
                    Some("lua") => ScriptLanguage::Lua,
                    _ => return Err("--language needs fennel or lua".into()),
                });
            }
            "-e" => {
                script = Some(Script::Inline(args.next().ok_or("-e needs code")?));
                script_args.extend(args);
                break;
            }
            "-" => {
                script = Some(Script::Stdin);
                script_args.extend(args);
                break;
            }
            "--init" => options
                .init_files
                .push(PathBuf::from(args.next().ok_or("--init needs a path")?)),
            "--history" => {
                options.history_file =
                    Some(PathBuf::from(args.next().ok_or("--history needs a path")?))
            }
            "--color" => {
                options.color = match args.next().as_deref() {
                    Some("auto") => Color::Auto,
                    Some("always") => Color::Always,
                    Some("never") => Color::Never,
                    _ => return Err("--color needs auto, always, or never".into()),
                };
            }
            "--" => {
                script = Some(script_path(args.next().ok_or("-- needs a script path")?));
                script_args.extend(args);
                break;
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option: {arg}").into()),
            _ => {
                script = Some(Script::File(PathBuf::from(arg)));
                script_args.extend(args);
                break;
            }
        }
    }
    if query.is_some()
        && (script.is_some()
            || task.is_some()
            || inspect
            || check
            || compile
            || output.is_some()
            || language.is_some())
    {
        return Err("--tasks/--task-help cannot be combined with a source, --task, -i, --check, --compile, --output or --language".into());
    }
    if task.is_some() && (check || compile || output.is_some() || language.is_some()) {
        return Err(
            "--task cannot be combined with --check, --compile, --output or --language".into(),
        );
    }
    if language.is_some() && script.is_none() {
        return Err("--language requires a script path, -, or -e CODE".into());
    }
    if check && script.is_none() {
        return Err("--check requires a script path, -, or -e CODE".into());
    }
    if check && inspect {
        return Err("--check cannot be combined with -i".into());
    }
    if compile && script.is_none() {
        return Err("--compile requires a script path, -, or -e CODE".into());
    }
    if compile && (inspect || check || language == Some(ScriptLanguage::Lua)) {
        return Err("--compile cannot be combined with -i, --check, or --language lua".into());
    }
    if output.is_some() && !compile {
        return Err("-o/--output requires --compile".into());
    }
    let project_file = if let Some(path) = project_path {
        Some(ProjectFile::select(&path)?)
    } else if task.is_some() || query.is_some() {
        Some(ProjectFile::discover(&std::env::current_dir()?)?)
    } else {
        None
    };
    if (check || compile)
        && project_file
            .as_ref()
            .is_some_and(|file| file.format() == ProjectFormat::Fennel)
    {
        return Err("--project selecting Fennel cannot be combined with --check/--compile; check/compile fino.fnl as a source or select a TOML project".into());
    }
    let project = project_file
        .as_ref()
        .filter(|file| file.format() == ProjectFormat::Toml)
        .map(|file| Project::load(file.manifest()))
        .transpose()?;
    // TOML queries retain the no-VM/no-initializer guarantee.
    if let Some(project) = &project {
        if let Some(query) = &query {
            show_project_query(
                project.manifest(),
                project.tasks().iter().map(|(name, task)| QueryTask {
                    name,
                    args: &task.args,
                    description: &task.description,
                    function: format!("{}.{}", task.module, task.function),
                }),
                query,
            )?;
            return Ok(());
        }
        if let Some(name) = &task {
            project.task(name)?;
        }
    }
    let input_file = match &script {
        Some(Script::File(path)) => Some(path.clone()),
        _ => None,
    };
    let output_file = output.as_deref().filter(|path| *path != Path::new("-"));
    if let Some(path) = output_file {
        validate_output(path, input_file.as_deref())
            .map_err(|error| format!("output {}: {error}", path.display()))?;
    }
    // Source collection is not evaluation. Keep the default OS SIGINT behavior
    // while waiting for stdin/EOF, rather than swallowing an idle interruption.
    let mut stdin_source = Vec::new();
    if matches!(script, Some(Script::Stdin)) {
        std::io::stdin().read_to_end(&mut stdin_source)?;
    }
    // Only this short-lived executable owns process stdio. Save the artifact
    // destination and redirect fd 1 before VM creation/producers; keep it that
    // way until process exit so buffered Lua/native writes cannot pollute Lua.
    let mut compiler_output = if compile {
        Some(compiler_stdout()?)
    } else {
        None
    };
    let runtime = Runtime::new()?;
    if let Some(project) = &project {
        project.configure(&runtime)?;
    }
    #[cfg(unix)]
    let _signals = install_interrupts(runtime.interrupt_handle())?;
    // Executable config has the same output/cancellation owner as scripts.
    // Detach/drain its stage before query output, task output or REPL admission.
    let fennel_project = if let Some(file) = project_file
        .as_ref()
        .filter(|file| file.format() == ProjectFormat::Fennel)
    {
        let connection = runtime.output().attach_stdout()?;
        let result = file.load_fennel(&runtime);
        let drained = connection.close();
        let project = evaluated(result, &options)?;
        drained?;
        project.configure()?;
        Some(project)
    } else {
        None
    };
    if let Some(query) = &query {
        let project = fennel_project
            .as_ref()
            .expect("TOML queries returned before VM construction");
        show_project_query(
            project.manifest(),
            project.tasks().iter().map(|(name, task)| QueryTask {
                name,
                args: &task.args,
                description: &task.description,
                function: format!("tasks.{name}.run"),
            }),
            query,
        )?;
        return Ok(());
    }
    if script.is_some() || task.is_some() {
        let connection = runtime.output().attach_stdout()?;
        let mut generated = None;
        let result = if let Some(name) = &task {
            if let Some(project) = &fennel_project {
                project.invoke(name, &script_args)
            } else {
                project
                    .as_ref()
                    .expect("task loads a project")
                    .invoke(&runtime, name, &script_args)
            }
        } else if compile {
            let result = match script.as_ref().expect("compile source checked") {
                Script::File(path) => runtime.compile_file(path),
                Script::Stdin => runtime.compile_source(&stdin_source, "<stdin>"),
                Script::Inline(source) => runtime.compile_source(source.as_bytes(), "<command>"),
            };
            result.map(|code| {
                generated = Some(code);
                mlua::MultiValue::new()
            })
        } else if check {
            match script.as_ref().expect("check source checked") {
                Script::File(path) => match language {
                    Some(language) => runtime.check_file_with_language(path, language),
                    None => runtime.check_file(path),
                },
                Script::Stdin => runtime.check_source(
                    &stdin_source,
                    "<stdin>",
                    language.unwrap_or(ScriptLanguage::Fennel),
                ),
                Script::Inline(source) => runtime.check_source(
                    source.as_bytes(),
                    "<command>",
                    language.unwrap_or(ScriptLanguage::Fennel),
                ),
            }
            .map(|()| mlua::MultiValue::new())
        } else {
            match script.expect("execution source checked") {
                Script::File(path) => match language {
                    Some(language) => runtime.run_file_with_language(&path, language, &script_args),
                    None => runtime.run_file(&path, &script_args),
                },
                Script::Stdin => runtime.run_source(
                    &stdin_source,
                    "<stdin>",
                    language.unwrap_or(ScriptLanguage::Fennel),
                    &script_args,
                ),
                Script::Inline(source) => runtime.run_source(
                    source.as_bytes(),
                    "<command>",
                    language.unwrap_or(ScriptLanguage::Fennel),
                    &script_args,
                ),
            }
        };
        let drained = connection.close();
        let values = evaluated(result, &options)?;
        drained?;
        if let Some(code) = generated {
            if let Some(path) = output_file {
                write_compiled_file(path, input_file.as_deref(), &code)
                    .map_err(|error| format!("output {}: {error}", path.display()))?;
            } else if let Some(output) = &mut compiler_output {
                write_generated(output, &code)?;
            }
        }
        if inspect {
            #[cfg(unix)]
            let _scope = _signals.frontend_scope();
            terminal::run_with_results(&runtime, options, &values)?;
        }
    } else {
        #[cfg(unix)]
        let _scope = _signals.frontend_scope();
        terminal::run(&runtime, options)?;
    }
    Ok(())
}

// A consumer may intentionally stop reading static CLI information early.
// Only these informational writes treat EPIPE as success; compiler artifacts,
// Lua I/O, the terminal and embedding hosts keep their existing contracts.
fn write_cli_output(
    write: impl FnOnce(&mut dyn Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut output = std::io::stdout().lock();
    match write(&mut output).and_then(|()| output.flush()) {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

fn evaluated<T>(
    result: mlua::Result<T>,
    options: &Options,
) -> Result<T, Box<dyn std::error::Error>> {
    result.map_err(|error| {
        if let Some(report) = error.downcast_ref::<DiagnosticError>() {
            report
                .diagnostic
                .render(
                    &report.kind,
                    &report.message,
                    options.color.enabled(std::io::stderr().is_terminal()),
                )
                .into()
        } else {
            error.into()
        }
    })
}

struct QueryTask<'a> {
    name: &'a str,
    args: &'a [String],
    description: &'a str,
    function: String,
}

fn show_project_query<'a>(
    manifest: &Path,
    mut tasks: impl Iterator<Item = QueryTask<'a>>,
    query: &ProjectQuery,
) -> std::io::Result<()> {
    match query {
        ProjectQuery::List => write_cli_output(|output| {
            writeln!(output, "Project: {}", manifest.display())?;
            for task in tasks {
                writeln!(
                    output,
                    "{}{}  {}",
                    task.name,
                    task_args(task.args),
                    task.description
                )?;
            }
            Ok(())
        }),
        ProjectQuery::Help(name) => {
            let task = tasks.find(|task| task.name == name).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("unknown task: {name}"),
                )
            })?;
            write_cli_output(|output| {
                writeln!(
                    output,
                    "{name}{}\n{}\nFunction: {}\nProject: {}",
                    task_args(task.args),
                    task.description,
                    task.function,
                    manifest.display()
                )
            })
        }
    }
}

fn task_args(args: &[String]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!(" {}", args.join(" "))
    }
}

fn output_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

// Validate again at commit because compile-time code can change filesystem state.
// This is ordinary destination handling, not a race-proof filesystem sandbox.
fn validate_output(
    path: &Path,
    input: Option<&Path>,
) -> std::io::Result<Option<std::fs::Permissions>> {
    use std::io::{Error, ErrorKind};
    if path.file_name().is_none() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "expected an output filename",
        ));
    }
    if !std::fs::metadata(output_parent(path))?.is_dir() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "output parent is not a directory",
        ));
    }
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "output must be a regular file, not a directory, symlink, or special file",
        ));
    }
    if let Some(input) = input
        && let Ok(source) = std::fs::metadata(input)
    {
        #[cfg(unix)]
        let same = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino()) == (source.dev(), source.ino())
        };
        #[cfg(not(unix))]
        let same = {
            let _ = source;
            std::fs::canonicalize(path)? == std::fs::canonicalize(input)?
        };
        if same {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "output aliases the input script",
            ));
        }
    }
    if metadata.permissions().readonly() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "output file is read-only",
        ));
    }
    Ok(Some(metadata.permissions()))
}

fn write_generated(output: &mut impl Write, code: &[u8]) -> std::io::Result<()> {
    output.write_all(code)?;
    if !code.ends_with(b"\n") {
        output.write_all(b"\n")?;
    }
    output.flush()
}

fn write_compiled_file(path: &Path, input: Option<&Path>, code: &[u8]) -> std::io::Result<()> {
    let permissions = validate_output(path, input)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".fennel-compile-")
        .tempfile_in(output_parent(path))?;
    write_generated(staged.as_file_mut(), code)?;
    // Surface data-write failures before replacing the old destination. Atomic
    // rename is not a promise of crash durability (the directory is not synced).
    staged.as_file().sync_all()?;
    validate_output(path, input)?;
    if let Some(permissions) = permissions {
        staged.as_file().set_permissions(permissions)?;
    }
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(unix)]
fn compiler_stdout() -> std::io::Result<std::fs::File> {
    std::io::stdout().flush()?;
    let artifact = rustix::io::fcntl_dupfd_cloexec(std::io::stdout(), 3)?;
    rustix::stdio::dup2_stdout(std::io::stderr())?;
    Ok(artifact.into())
}

#[cfg(not(unix))]
fn compiler_stdout() -> std::io::Result<std::fs::File> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "--compile output isolation currently requires Unix; use Runtime::compile_file or compile_source in an embedding host",
    ))
}

// Signal ownership belongs to the executable. Embedders use InterruptHandle
// with their own signal/event system; Runtime and terminal::run install none.
#[cfg(unix)]
fn install_interrupts(handle: fino::InterruptHandle) -> std::io::Result<Signals> {
    use std::sync::{Arc, atomic::AtomicBool};

    let command_scope = Arc::new(AtomicBool::new(true));
    let idle_exit = Arc::clone(&command_scope);
    // SAFETY: request and the scope load use only lock-free atomics. The idle
    // branch calls signal-hook's signal-safe _exit wrapper without stdio/cleanup.
    unsafe {
        signal_hook::low_level::register(signal_hook::consts::SIGINT, move || {
            if !handle.request() && idle_exit.load(std::sync::atomic::Ordering::Acquire) {
                signal_hook::low_level::exit(130);
            }
        })
    }?;
    // The registry owns the callback through final diagnostics and stdio teardown.
    // Unregistering would leave its handler installed without an action.
    Ok(Signals { command_scope })
}

#[cfg(unix)]
struct Signals {
    command_scope: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(unix)]
impl Signals {
    fn frontend_scope(&self) -> FrontendScope<'_> {
        // Match terminal::run_inner before setup can enter raw mode or spawn a
        // presentation child. Mixed-TTY frontends use ordinary line input.
        let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        self.command_scope
            .store(!interactive, std::sync::atomic::Ordering::Release);
        FrontendScope(self)
    }
}

#[cfg(unix)]
struct FrontendScope<'a>(&'a Signals);

#[cfg(unix)]
impl Drop for FrontendScope<'_> {
    fn drop(&mut self) {
        self.0
            .command_scope
            .store(true, std::sync::atomic::Ordering::Release);
    }
}
