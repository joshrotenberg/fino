use std::{
    cell::RefCell,
    io::{self, IsTerminal, Write},
};

use rustyline::{
    CompletionType, Config, Context, Editor, Helper,
    completion::{Completer, longest_common_prefix},
    error::ReadlineError,
    highlight::Highlighter,
    hint::{Hint, Hinter},
    history::MemHistory,
    validate::Validator,
};

use unicode_segmentation::UnicodeSegmentation;

use crate::cli_input::Input;

use fino::{
    InterruptHandle, Repl, ReplInput,
    mlua::{self, Function, Lua, MultiValue, Value},
};

// Luau's print buffers C stdout when piped. Use the same stream as the prompt
// and result printer so a caller can read each response before sending the next.
pub(super) fn install_print(lua: &Lua) -> mlua::Result<()> {
    install_print_to(lua, || io::stdout().lock())
}

pub(super) fn install_print_to<W: Write + 'static>(
    lua: &Lua,
    output: impl Fn() -> W + 'static,
) -> mlua::Result<()> {
    let tostring: Function = lua.globals().get("tostring")?;
    let print = lua.create_function(move |_, values: MultiValue| {
        let mut output = output();
        for (i, value) in values.into_iter().enumerate() {
            let text: mlua::LuaString = tostring.call(value)?;
            if i != 0 {
                output.write_all(b"\t")?;
            }
            output.write_all(&text.as_bytes())?;
        }
        writeln!(output)?;
        output.flush()?;
        Ok(())
    })?;
    lua.globals().set("print", print)
}

pub(super) fn run(repl: &mut Repl, input: &Input, interrupt: &InterruptHandle) -> mlua::Result<()> {
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    // Rustyline 19 uses its own buffered stdin for these terminal types.
    // Keep command lines and script input on our shared reader in that mode.
    let basic_terminal = std::env::var("TERM").is_ok_and(|term| {
        ["dumb", "cons25", "emacs"]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&term))
    });
    if terminal && !basic_terminal {
        return run_terminal(repl, interrupt);
    }

    let mut output = io::stdout().lock();
    let mut source = Vec::new();
    loop {
        if terminal {
            let prompt = if source.is_empty() {
                "fino=> "
            } else {
                "...=> "
            };
            write!(output, "{prompt}")?;
            output.flush()?;
        }
        let line_start = source.len();
        if input.read_until_newline(&mut source)? == 0 {
            if terminal && !source.is_empty() {
                source.clear();
                writeln!(output)?;
                continue;
            }
            break;
        }
        if terminal
            && let Ok(line) = std::str::from_utf8(&source[line_start..])
            && line.contains('\x08')
        {
            let mut edited = String::with_capacity(line.len());
            for cluster in line.graphemes(true) {
                if cluster == "\x08" {
                    if let Some((start, _)) = edited.grapheme_indices(true).next_back() {
                        edited.truncate(start);
                    }
                } else {
                    edited.push_str(cluster);
                }
            }
            source.truncate(line_start);
            source.extend_from_slice(edited.as_bytes());
        }
        match std::str::from_utf8(&source) {
            Err(e) => writeln!(
                io::stderr().lock(),
                "<repl>: invalid UTF-8 at byte {}",
                e.valid_up_to() + 1
            )?,
            Ok(text) => {
                if !evaluate(repl, text, interrupt, &mut output)? {
                    continue;
                }
            }
        }
        source.clear();
    }
    if source.is_empty() {
        Ok(())
    } else {
        Err(mlua::Error::runtime("incomplete REPL input"))
    }
}

// The editor borrows the same REPL used for evaluation. The prefix holds
// earlier lines of the current form so completion can see its full context.
struct Terminal<'a> {
    repl: &'a mut Repl,
    prefix: String,
    preview: RefCell<Option<CompletionPreview>>,
    discarding: bool,
}

impl Completer for Terminal<'_> {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        if self.discarding {
            return Ok((pos, Vec::new()));
        }
        let input = format!("{}{line}", self.prefix);
        let (start, candidates) = self
            .repl
            .complete(&input, self.prefix.len() + pos)
            .map_err(|error| ReadlineError::Io(io::Error::other(error.to_string())))?;
        let start = start.saturating_sub(self.prefix.len());
        if candidates.len() < 2 {
            return Ok((start, candidates));
        }
        // Rustyline's list pager expects a u16 candidate count and reads
        // additional keys itself. Show a non-inserting preview in the editor
        // instead, so Ctrl-C and further edits work on any size of table.
        let preview = if candidates.len() <= 24
            && candidates.iter().map(String::len).sum::<usize>() <= 1024
        {
            candidates.join("  ")
        } else {
            format!(
                "To narrow {} matches, type a longer prefix.",
                candidates.len()
            )
        };
        self.preview
            .replace(Some(CompletionPreview(format!("\n{preview}"))));
        // Candidates are sorted, so the endpoints determine the shared prefix.
        let common = longest_common_prefix(&[&candidates[0], &candidates[candidates.len() - 1]])
            .unwrap_or(&line[start..pos])
            .to_owned();
        Ok((start, vec![common]))
    }
}

struct CompletionPreview(String);

impl Hint for CompletionPreview {
    fn display(&self) -> &str {
        &self.0
    }
    fn completion(&self) -> Option<&str> {
        None
    }
}

impl Highlighter for Terminal<'_> {}
impl Hinter for Terminal<'_> {
    type Hint = CompletionPreview;

    fn hint(&self, _: &str, _: usize, _: &Context<'_>) -> Option<Self::Hint> {
        // The completion redraw consumes this hint. The next edit clears it.
        self.preview.take()
    }
}
impl Validator for Terminal<'_> {}
impl Helper for Terminal<'_> {}

fn run_terminal(repl: &mut Repl, interrupt: &InterruptHandle) -> mlua::Result<()> {
    let config = Config::builder()
        .completion_type(CompletionType::List)
        .build();
    let mut editor = Editor::<Terminal, MemHistory>::with_history(config, MemHistory::new())
        .map_err(mlua::Error::external)?;
    editor.set_helper(Some(Terminal {
        repl,
        prefix: String::new(),
        preview: RefCell::default(),
        discarding: false,
    }));

    let mut prompt = "fino=> ";
    loop {
        let line = editor.readline(prompt);
        let terminal = editor.helper_mut().expect("editor has a REPL");
        let mut completed = None;
        match line {
            Ok(_) if terminal.discarding => {}
            Ok(line) => {
                terminal.prefix.push_str(&line);
                terminal.prefix.push('\n');
                if !evaluate(
                    terminal.repl,
                    &terminal.prefix,
                    interrupt,
                    &mut io::stdout().lock(),
                )? {
                    prompt = "...=> ";
                    continue;
                }
                completed = Some(terminal.prefix.trim_end().to_owned());
            }
            Err(ReadlineError::Eof) if terminal.prefix.is_empty() => return Ok(()),
            Err(ReadlineError::Eof) => {}
            Err(ReadlineError::Interrupted) => terminal.discarding = false,
            Err(error) => {
                let encoding = match error {
                    ReadlineError::Io(e) if e.kind() == io::ErrorKind::InvalidData => "UTF-8",
                    #[cfg(windows)]
                    ReadlineError::Decode(_) => "UTF-16",
                    other => return Err(mlua::Error::external(other)),
                };
                // The editor may have lost a bracketed paste's end marker.
                // Later input could still belong to that discarded paste.
                terminal.discarding = true;
                writeln!(
                    io::stderr().lock(),
                    "<repl>: invalid {encoding} input. Press Ctrl-C to resume or Ctrl-D to exit."
                )?;
            }
        }
        terminal.prefix.clear();
        prompt = if terminal.discarding {
            "discard=> "
        } else {
            "fino=> "
        };
        // Record a complete form, including a multiline one, as one entry.
        if let Some(entry) = completed.filter(|entry| !entry.trim().is_empty()) {
            editor
                .add_history_entry(entry)
                .map_err(mlua::Error::external)?;
        }
    }
}

/// Returns false when another input line is needed.
fn evaluate(
    repl: &mut Repl,
    source: &str,
    interrupt: &InterruptHandle,
    output: &mut impl Write,
) -> mlua::Result<bool> {
    match interrupt.run(|| repl.eval(source)) {
        Ok(ReplInput::Incomplete) => return Ok(false),
        Ok(ReplInput::Display(text)) => {
            writeln!(output, "{text}")?;
            output.flush()?;
        }
        Ok(ReplInput::Values(values)) if !values.is_empty() => {
            let rendered = values
                .iter()
                .map(render)
                .collect::<mlua::Result<Vec<_>>>()?;
            writeln!(output, "{}", rendered.join("\t"))?;
            output.flush()?;
        }
        Ok(ReplInput::Values(_)) => {}
        Err(error) => writeln!(io::stderr().lock(), "{error}")?,
    }
    Ok(true)
}

fn scalar(value: &Value) -> mlua::Result<String> {
    match value {
        Value::Nil
        | Value::Boolean(_)
        | Value::Number(_)
        | Value::Integer(_)
        | Value::Vector(_) => value.to_string(),
        Value::String(text) => Ok(format!("{text:?}")),
        other => Ok(format!("#<{}>", other.type_name())),
    }
}

pub(super) fn render(value: &Value) -> mlua::Result<String> {
    let Value::Table(table) = value else {
        return scalar(value);
    };
    // A row fits on one line. Bound the work for arbitrary script results and
    // avoid invoking __tostring or descending into cyclic tables.
    let mut fields = Vec::new();
    for pair in table.pairs::<Value, Value>().take(17) {
        if fields.len() == 16 {
            return Ok("{…}".into());
        }
        let (key, value) = pair?;
        fields.push(format!("{} {}", scalar(&key)?, scalar(&value)?));
    }
    fields.sort();
    Ok(format!("{{{}}}", fields.join(", ")))
}
