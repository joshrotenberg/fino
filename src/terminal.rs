//! Terminal editing and rendering. Language decisions are delegated to Session.
use std::borrow::Cow;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use rustyline::completion::{Completer, Pair};
use rustyline::error::ReadlineError;
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::hint::{Hinter, HistoryHinter};
use rustyline::history::DefaultHistory;
use rustyline::validate::{ValidationContext, ValidationResult, Validator};
use rustyline::{CompletionType, Config, Context, Editor, ExternalPrinter, Helper};

use crate::presentation::{EditorDraft, ExternalEditor};
use crate::{Event, Runtime, Session, Submission};

#[derive(Clone, Copy, Default)]
pub enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

impl Color {
    pub fn enabled(self, interactive: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => {
                interactive
                    && std::env::var_os("NO_COLOR").is_none()
                    && std::env::var("TERM").is_ok_and(|v| v != "dumb")
            }
        }
    }
}

#[derive(Default)]
pub struct Options {
    pub color: Color,
    pub no_init: bool,
    pub init_files: Vec<PathBuf>,
    pub no_history: bool,
    pub history_file: Option<PathBuf>,
}

// Terminal diagnostics are best effort, including when stderr is disconnected.
fn report_diagnostic(message: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "{message}");
}

struct Closing(Arc<AtomicBool>);
impl Drop for Closing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

// Keep the bounded Output queue intact while a child owns the screen. The worker
// waits outside the writer/router lock; producers retain their normal backpressure.
#[derive(Clone, Default)]
struct PresentationGate {
    state: Arc<(Mutex<bool>, Condvar)>,
}

impl PresentationGate {
    fn pause(&self) -> io::Result<PresentationPause> {
        let (paused, _) = &*self.state;
        *paused
            .lock()
            .map_err(|_| io::Error::other("presentation lock poisoned"))? = true;
        Ok(PresentationPause { gate: self.clone() })
    }
}

struct PresentationPause {
    gate: PresentationGate,
}
impl Drop for PresentationPause {
    fn drop(&mut self) {
        let (paused, resumed) = &*self.gate.state;
        if let Ok(mut paused) = paused.lock() {
            *paused = false;
            resumed.notify_all();
        }
    }
}

fn present(text: String, interactive: bool) -> io::Result<()> {
    if interactive {
        match crate::presentation::Pager::from_env()
            .and_then(|pager| pager.map(|pager| pager.show(&text)).transpose())
        {
            Ok(Some(status)) => {
                if !status.success() && status.code().is_some() {
                    report_diagnostic(format_args!("Pager exited with {status}."));
                }
                return Ok(());
            }
            Ok(None) => {}
            Err(error) => {
                report_diagnostic(format_args!("Pager: {error}; displaying plain output."))
            }
        }
    }
    crate::output::write_stdout(format!("{text}\n"))
}

#[derive(Clone, Copy)]
enum EditRequest {
    Fresh,
    Last,
    Draft,
}

fn edit_request(line: &str) -> Option<Result<EditRequest, &'static str>> {
    let mut words = line.split_whitespace();
    if words.next() != Some(",edit") {
        return None;
    }
    Some(match (words.next(), words.next()) {
        (None, None) => Ok(EditRequest::Fresh),
        (Some("last"), None) => Ok(EditRequest::Last),
        (Some("draft"), None) => Ok(EditRequest::Draft),
        _ => Err("Usage: ,edit [last|draft]"),
    })
}

fn load_request(line: &str) -> Option<Result<PathBuf, String>> {
    if line.split_whitespace().next() != Some(",load") {
        return None;
    }
    Some(match shell_words::split(line) {
        Ok(words) if words.len() == 1 => Ok(PathBuf::from(".repl.fnl")),
        Ok(words) if words.len() == 2 => Ok(PathBuf::from(&words[1])),
        Ok(_) => Err("Usage: ,load [FILE.fnl] (quote paths containing spaces)".into()),
        Err(error) => Err(format!("load path: {error}")),
    })
}

fn load_source(session: &Session, path: &std::path::Path, color: bool) -> Result<String, String> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("fnl") {
        return Err(
            "Use ,load for .fnl files in live scope; repl.load_file handles .lua chunks.".into(),
        );
    }
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("load {}: {error}", path.display()))?;
    if session
        .incomplete(&source)
        .map_err(|error| error.to_string())?
    {
        if let Some(mut error) = session
            .check_source(&source, &path.to_string_lossy())
            .map_err(|error| error.to_string())?
        {
            error.message = format!("incomplete file; nothing submitted: {}", error.message);
            return Err(error.diagnostic.render(&error.kind, &error.message, color));
        }
        return Err(format!(
            "load {}: incomplete file; nothing submitted",
            path.display()
        ));
    }
    Ok(format!("{source}\n"))
}

fn saved_draft(draft: &Option<EditorDraft>) {
    if let Some(draft) = draft {
        report_diagnostic(format_args!(
            "Draft saved: {} (reopen with ,edit draft)",
            draft.path().display()
        ));
    }
}

fn discard_draft(draft: &mut Option<EditorDraft>) {
    if let Some(current) = draft
        && let Err(error) = current.discard()
    {
        report_diagnostic(format_args!("Draft cleanup: {error}"));
        saved_draft(draft);
        return;
    }
    *draft = None;
}

fn edit(
    request: EditRequest,
    last_input: Option<&str>,
    draft: &mut Option<EditorDraft>,
    gate: &PresentationGate,
) -> Option<String> {
    let result = (|| -> io::Result<Option<String>> {
        let seed = match request {
            EditRequest::Fresh => Some(""),
            EditRequest::Last => {
                Some(last_input.ok_or_else(|| io::Error::other("no previous input"))?)
            }
            EditRequest::Draft => None,
        };
        if let Some(seed) = seed {
            let next = EditorDraft::create(seed)?;
            // Older failed/cancelled drafts stay on disk if replaced deliberately.
            saved_draft(draft);
            *draft = Some(next);
        }
        let current = draft
            .as_ref()
            .ok_or_else(|| io::Error::other("no saved draft"))?;
        crate::output::write_stdout(format!("Editing draft: {}\n", current.path().display()))?;
        let status = {
            let _pause = gate.pause()?;
            ExternalEditor::from_env()?.edit(current)?
        };
        if !status.success() {
            report_diagnostic(format_args!(
                "Editor ended with {status}; nothing submitted."
            ));
            return Ok(None);
        }
        let source = current.read()?;
        if source.trim().is_empty() {
            crate::output::write_stdout("Empty draft; nothing submitted.\n".into())?;
            discard_draft(draft);
            return Ok(None);
        }
        crate::output::write_stdout(
            "Draft ready: Enter submits; Ctrl-C cancels and keeps the saved file.\n".into(),
        )?;
        // Editors conventionally append a final newline. Leave inner newlines
        // intact, and let the normal input boundary supply the terminating one.
        Ok(Some(
            source
                .strip_suffix("\r\n")
                .or_else(|| source.strip_suffix('\n'))
                .unwrap_or(&source)
                .to_owned(),
        ))
    })();
    match result {
        Ok(Some(source)) => Some(source),
        other => {
            if let Err(error) = other {
                report_diagnostic(format_args!("Editor: {error}; nothing submitted."));
            }
            saved_draft(draft);
            None
        }
    }
}

fn state_path() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|p| p.join("fennel-repl/history"))
}

fn startup_files(options: &Options) -> Vec<(PathBuf, bool)> {
    let mut paths = Vec::new();
    if !options.no_init {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        if let Some(config) = config {
            paths.push((config.join("fennel-repl/init.fnl"), false));
        }
        paths.push((PathBuf::from(".repl.fnl"), false));
    }
    paths.extend(options.init_files.iter().cloned().map(|p| (p, true)));
    paths
}

fn initial_source(
    session: &Session,
    source: &str,
    filename: &str,
    color: bool,
) -> Result<Event, Box<dyn std::error::Error>> {
    session.recording(false)?;
    session.filename(filename)?;
    let source = format!("{source}\n");
    let mut event = session.advance(Submission::Source(&source))?;
    loop {
        match event {
            Event::Read { depth: 0 } => return Ok(event),
            Event::Read { .. } => {
                return Err(format!("startup {filename}: incomplete expression").into());
            }
            Event::Error {
                kind,
                message,
                diagnostic,
            } => {
                return Err(format!(
                    "startup {filename}: {}",
                    diagnostic.render(&kind, &message, color)
                )
                .into());
            }
            Event::Finished => return Err("startup file exited the REPL".into()),
            Event::Page(text) => present(text, false)?,
            Event::Values(_) => {}
        }
        event = session.advance(Submission::Continue)?;
    }
}

/// Run the terminal frontend. An error after session creation abandons that
/// session; create a fresh Runtime to retry. This never executes pending code
/// implicitly to unwind a failed session.
pub fn run(runtime: &Runtime, options: Options) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(runtime, options, None)
}

/// Enter a Fennel session with live script returns. `workspace` is the first
/// value (nil for zero returns); `script-results` is a packed table with `n`.
/// Both are installed as globals and saved session locals before startup files;
/// nil workspace is a valid local binding. Startup can deliberately redefine them.
/// The seed is not numbered/printed. Locals/macros from the script stay private.
/// Values must belong to this Runtime. The caller must finish script evaluation
/// and close its output sink first. This installs no signal handler.
pub fn run_with_results(
    runtime: &Runtime,
    options: Options,
    values: &mlua::MultiValue,
) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(runtime, options, Some(values))
}

fn run_inner(
    runtime: &Runtime,
    options: Options,
    values: Option<&mlua::MultiValue>,
) -> Result<(), Box<dyn std::error::Error>> {
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let color = options.color.enabled(interactive);
    type Writer = Box<dyn FnMut(String) -> io::Result<()> + Send>;
    let writer: Arc<Mutex<Writer>> = Arc::new(Mutex::new(Box::new(crate::output::write_stdout)));
    let route = Arc::clone(&writer);
    let gate = PresentationGate::default();
    let output_gate = gate.clone();
    // Declare the connection before the editor: on early return the editor drops
    // first, disconnecting rustyline's receiver before the output worker joins.
    let connection = runtime.output().attach(move |message| {
        let (paused, resumed) = &*output_gate.state;
        let _guard = resumed
            .wait_while(
                paused
                    .lock()
                    .map_err(|_| io::Error::other("presentation lock poisoned"))?,
                |paused| *paused,
            )
            .map_err(|_| io::Error::other("presentation lock poisoned"))?;
        route
            .lock()
            .map_err(|_| io::Error::other("terminal output lock poisoned"))?(message)
    })?;
    if let Some(values) = values {
        let packed = runtime.lua().create_sequence_from(values.iter().cloned())?;
        packed.raw_set("n", values.len())?;
        runtime.lua().globals().raw_set("script-results", packed)?;
        runtime.lua().globals().raw_set(
            "workspace",
            values.front().cloned().unwrap_or(mlua::Value::Nil),
        )?;
    }
    let session = Rc::new(runtime.session()?);
    let mut event = session.advance(Submission::Continue)?;
    if values.is_some() {
        event = initial_source(
            &session,
            "(local (script-results workspace) (values _G.script-results _G.workspace))",
            "<script-results>",
            color,
        )?;
    }
    for (path, required) in startup_files(&options) {
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(err) if !required && err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(format!("startup {}: {err}", path.display()).into()),
        };
        if session.incomplete(&source)? {
            if let Some(mut error) = session.check_source(&source, &path.to_string_lossy())? {
                error.message = format!("incomplete expression: {}", error.message);
                return Err(error
                    .diagnostic
                    .render(&error.kind, &error.message, color)
                    .into());
            }
            return Err(format!("startup {}: incomplete expression", path.display()).into());
        }
        event = initial_source(&session, &source, &path.to_string_lossy(), color)?;
    }
    session.recording(true)?;
    session.filename("<repl>")?;

    let history_path = if options.no_history {
        None
    } else {
        options.history_file.or_else(state_path)
    };
    let mut editor = if interactive {
        let config = Config::builder()
            .completion_type(CompletionType::List)
            .history_ignore_space(true)
            .max_history_size(1000)?
            .build();
        let mut editor = Editor::<ShellHelper, DefaultHistory>::with_config(config)?;
        editor.set_helper(Some(ShellHelper {
            session: Rc::clone(&session),
            color,
            hinter: HistoryHinter::new(),
        }));
        if let Some(path) = &history_path {
            match editor.load_history(path) {
                Ok(()) => {}
                Err(ReadlineError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => report_diagnostic(format_args!("History: {err}")),
            }
        }
        crate::output::write_stdout("Fino · Lua 5.4 · (h) for help · ,exit to leave\n".into())?;
        Some(editor)
    } else {
        None
    };
    // This guard drops before the editor on *every* exit path, without needing
    // the router mutex (the printer worker may be blocked while holding it).
    let closing = Arc::new(AtomicBool::new(false));
    let closing_guard = Closing(Arc::clone(&closing));
    if let Some(editor) = &mut editor {
        // Dumb/unsupported terminals keep the plain stdout route.
        if let Ok(mut printer) = editor.create_external_printer() {
            *writer
                .lock()
                .map_err(|_| io::Error::other("terminal output lock poisoned"))? =
                Box::new(move |message| {
                    if closing.load(Ordering::Acquire) {
                        return crate::output::write_stdout(message);
                    }
                    let fallback = message.clone();
                    match printer.print(message) {
                        Ok(()) => Ok(()),
                        Err(_) if closing.load(Ordering::Acquire) => {
                            crate::output::write_stdout(fallback)
                        }
                        Err(error) => Err(io::Error::other(error.to_string())),
                    }
                });
        }
    }

    let mut last_input = None;
    let mut draft = None;
    let mut initial: Option<String> = None;
    let mut submitted_draft = false;
    let mut draft_failed = false;
    let mut loading: Option<PathBuf> = None;
    loop {
        event = match event {
            Event::Read { depth } => {
                if let Some(path) = loading.take() {
                    session.filename("<repl>")?;
                    if depth != 0 {
                        // A file must never consume the next terminal expression
                        // as an accidental continuation, even after comma commands.
                        report_diagnostic(format_args!(
                            "load {}: incomplete input cleared.",
                            path.display()
                        ));
                        event = session.advance(Submission::CancelInput)?;
                        continue;
                    }
                }
                if depth == 0 && submitted_draft {
                    if draft_failed {
                        saved_draft(&draft);
                    } else {
                        discard_draft(&mut draft);
                    }
                    submitted_draft = false;
                    draft_failed = false;
                }
                let prompt = if depth == 0 {
                    format!("fnl[{}]> ", session.next_result()?)
                } else {
                    "    ..> ".to_owned()
                };
                let input = if let Some(editor) = &mut editor {
                    let reviewing = initial.take();
                    let read = match &reviewing {
                        Some(source) => editor.readline_with_initial(&prompt, (source, "")),
                        None => editor.readline(&prompt),
                    };
                    match read {
                        Ok(line) => {
                            if depth == 0
                                && let Some(request) = edit_request(&line)
                            {
                                match request {
                                    Ok(request) => {
                                        initial =
                                            edit(request, last_input.as_deref(), &mut draft, &gate)
                                    }
                                    Err(message) => report_diagnostic(format_args!("{message}")),
                                }
                                event = Event::Read { depth };
                                continue;
                            }
                            if reviewing.is_some() {
                                if let Some(current) = &draft
                                    && let Err(error) = current.save(&line)
                                {
                                    report_diagnostic(format_args!(
                                        "Draft save: {error}; nothing submitted."
                                    ));
                                    initial = Some(line);
                                    event = Event::Read { depth };
                                    continue;
                                }
                                submitted_draft = true;
                            }
                            if !line.trim().is_empty() && !line.trim_start().starts_with(',') {
                                last_input = Some(line.clone());
                            }
                            editor.add_history_entry(line.as_str())?;
                            Some(format!("{line}\n"))
                        }
                        Err(ReadlineError::Interrupted) => {
                            crate::output::write_stdout("Input cleared.\n".into())?;
                            if reviewing.is_some() {
                                saved_draft(&draft);
                            }
                            if depth == 0 {
                                event = Event::Read { depth };
                                continue;
                            }
                            event = session.advance(Submission::CancelInput)?;
                            continue;
                        }
                        Err(ReadlineError::Eof) => None,
                        Err(err) => return Err(err.into()),
                    }
                } else {
                    let mut line = String::new();
                    if io::stdin().read_line(&mut line)? == 0 {
                        None
                    } else {
                        if depth == 0 && edit_request(&line).is_some() {
                            report_diagnostic(format_args!(
                                "External editor requires an interactive terminal; nothing submitted."
                            ));
                            event = Event::Read { depth };
                            continue;
                        }
                        Some(line)
                    }
                };
                match input {
                    Some(mut input) => {
                        if depth == 0
                            && let Some(request) = load_request(&input)
                        {
                            match request.and_then(|path| {
                                load_source(&session, &path, color).map(|source| (path, source))
                            }) {
                                Ok((path, source)) => {
                                    session.filename(&path.to_string_lossy())?;
                                    loading = Some(path);
                                    last_input = Some(source.clone());
                                    input = source;
                                }
                                Err(error) => {
                                    report_diagnostic(format_args!("{error}"));
                                    if submitted_draft {
                                        draft_failed = true;
                                    }
                                    event = Event::Read { depth };
                                    continue;
                                }
                            }
                        }
                        session.advance(Submission::Source(&input))?
                    }
                    None => session.advance(Submission::Eof)?,
                }
            }
            Event::Values(values) => {
                crate::output::write_stdout(format!("{}\n", paint(&values.join("\t"), color)))?;
                session.advance(Submission::Continue)?
            }
            Event::Page(text) => {
                {
                    let _pause = gate.pause()?;
                    present(text, interactive)?;
                }
                session.advance(Submission::Continue)?
            }
            Event::Error {
                kind,
                message,
                diagnostic,
            } => {
                if submitted_draft {
                    draft_failed = true;
                }
                if kind == "Interrupted" {
                    report_diagnostic(format_args!("Evaluation interrupted."));
                } else if kind != "InputCancelled" {
                    report_diagnostic(format_args!(
                        "{}",
                        diagnostic.render(&kind, &message, color)
                    ));
                }
                session.advance(Submission::Continue)?
            }
            Event::Finished => break,
        };
        io::stdout().flush()?;
    }
    if submitted_draft && !draft_failed {
        discard_draft(&mut draft);
    }
    saved_draft(&draft);
    if let (Some(editor), Some(path)) = (&mut editor, &history_path) {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        editor.append_history(path)?;
    }
    drop(closing_guard);
    drop(editor);
    connection.close()?;
    Ok(())
}

struct ShellHelper {
    session: Rc<Session>,
    color: bool,
    hinter: HistoryHinter,
}

impl Helper for ShellHelper {}

impl Completer for ShellHelper {
    type Candidate = Pair;
    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let start = completion_start(line, pos);
        let candidates = self
            .session
            .complete(&line[start..pos], &line[..pos])
            .map_err(|err| ReadlineError::Io(io::Error::other(err.to_string())))?;
        let mut candidates = candidates;
        let fragment = &line[start..pos];
        if line[..start].trim().is_empty() {
            candidates.extend(
                [",edit", ",load"]
                    .into_iter()
                    .filter(|word| word.starts_with(fragment))
                    .map(str::to_owned),
            );
        } else if line[..start].trim() == ",edit" {
            candidates.extend(
                ["last", "draft"]
                    .into_iter()
                    .filter(|word| word.starts_with(fragment))
                    .map(str::to_owned),
            );
        }
        candidates.sort();
        candidates.dedup();
        Ok((
            start,
            candidates
                .into_iter()
                .map(|s| Pair {
                    display: s.clone(),
                    replacement: s,
                })
                .collect(),
        ))
    }
}

pub fn completion_start(line: &str, pos: usize) -> usize {
    line[..pos]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace() || "()[]{}\"'`".contains(*c))
        .map_or(0, |(i, c)| i + c.len_utf8())
}

impl Hinter for ShellHelper {
    type Hint = String;
    fn hint(&self, line: &str, pos: usize, ctx: &Context<'_>) -> Option<String> {
        self.hinter.hint(line, pos, ctx)
    }
}

impl Validator for ShellHelper {
    fn validate(&self, ctx: &mut ValidationContext<'_>) -> rustyline::Result<ValidationResult> {
        let incomplete = self
            .session
            .incomplete(ctx.input())
            .map_err(|err| ReadlineError::Io(io::Error::other(err.to_string())))?;
        Ok(if incomplete {
            ValidationResult::Incomplete
        } else {
            ValidationResult::Valid(None)
        })
    }
}

impl Highlighter for ShellHelper {
    fn highlight<'l>(&self, line: &'l str, _: usize) -> Cow<'l, str> {
        if self.color {
            Cow::Owned(paint(line, true))
        } else {
            Cow::Borrowed(line)
        }
    }
    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, prompt: &'p str, _: bool) -> Cow<'b, str> {
        if self.color {
            Cow::Owned(format!("\x1b[1;36m{prompt}\x1b[0m"))
        } else {
            Cow::Borrowed(prompt)
        }
    }
    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        if self.color {
            Cow::Owned(format!("\x1b[90m{hint}\x1b[0m"))
        } else {
            Cow::Borrowed(hint)
        }
    }
    fn highlight_char(&self, _: &str, _: usize, _: CmdKind) -> bool {
        self.color
    }
}

/// Lightweight Fennel token colors, preserving Unicode and display width.
pub fn paint(text: &str, enabled: bool) -> String {
    if !enabled {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let style = match ch {
            ';' => {
                while chars.peek().is_some_and(|(_, c)| *c != '\n') {
                    chars.next();
                }
                Some("90")
            }
            '"' => {
                let mut escaped = false;
                for (_, c) in chars.by_ref() {
                    if !escaped && c == '"' {
                        break;
                    }
                    escaped = !escaped && c == '\\';
                }
                Some("32")
            }
            '(' | ')' | '[' | ']' | '{' | '}' => Some("90"),
            c if c.is_whitespace() => None,
            _ => {
                while chars
                    .peek()
                    .is_some_and(|(_, c)| !c.is_whitespace() && !"()[]{}\";".contains(*c))
                {
                    chars.next();
                }
                let end = chars.peek().map_or(text.len(), |(i, _)| *i);
                let token = &text[start..end];
                if token.starts_with(':') {
                    Some("35")
                } else if matches!(token, "nil" | "true" | "false") || token.parse::<f64>().is_ok()
                {
                    Some("33")
                } else if matches!(
                    token,
                    "fn" | "local"
                        | "let"
                        | "if"
                        | "each"
                        | "do"
                        | "macro"
                        | "lambda"
                        | "var"
                        | "set"
                ) {
                    Some("34")
                } else {
                    None
                }
            }
        };
        let end = chars.peek().map_or(text.len(), |(i, _)| *i);
        if let Some(style) = style {
            out.push_str(&format!("\x1b[{style}m"));
        }
        out.push_str(&text[start..end]);
        if style.is_some() {
            out.push_str("\x1b[0m");
        }
    }
    out
}
