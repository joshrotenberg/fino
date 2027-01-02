use std::{
    cell::RefCell,
    fmt::Write as _,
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

use crate::{
    cli_input::Input,
    repl_text::{identifier, scalar},
};

use fino::{
    InterruptHandle, Repl, ReplInput, ScriptExit,
    mlua::{self, Function, Lua, MultiValue, Value},
};

// Luau's print buffers C stdout when piped. Use the same stream as the prompt
// and result printer so a caller can read each response before sending the next.
pub(super) fn install_print(lua: &Lua) -> mlua::Result<()> {
    install_print_to(lua, crate::cli_stdout::stdout)
}

pub(super) fn install_batch_print(lua: &Lua) -> mlua::Result<()> {
    #[cfg(windows)]
    if stdout_is_windows_console() {
        // Keep the native printer's console code-page behavior.
        return Ok(());
    }

    let emit = lua.create_function(|_, (text, tab): (Option<mlua::LuaString>, bool)| {
        let mut stdout = io::stdout().lock();
        // Like native batch print, stdout writes are best-effort.
        if let Some(text) = text {
            if tab {
                let _ = stdout.write_all(b"\t");
            }
            let _ = write_batch_text(&mut stdout, &text.as_bytes());
        } else {
            let _ = write_batch_text(&mut stdout, b"\n");
            let _ = stdout.flush();
        }
        Ok(())
    })?;
    // Convert in Luau so a caller's pcall receives the original __tostring error value.
    let print: Function = lua
        .load(
            r#"
local emit = ...
local pack, tostring = table.pack, tostring
return function(...)
    local args = pack(...)
    for index = 1, args.n do
        emit(tostring(args[index]), index > 1)
    end
    emit(nil, false)
end
"#,
        )
        .set_name("=Fino batch print")
        .call(emit)?;
    lua.globals().set("print", print)
}

#[cfg(windows)]
fn stdout_is_windows_console() -> bool {
    use windows_sys::Win32::System::Console::{GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE};

    let mut mode = 0;
    // SAFETY: mode is a valid out pointer. GetConsoleMode rejects invalid and non-console handles.
    unsafe { GetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), &mut mode) != 0 }
}

fn write_batch_text(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    #[cfg(windows)]
    return write_windows_text(output, bytes);
    #[cfg(not(windows))]
    output.write_all(bytes)
}

#[cfg(any(windows, test))]
fn write_windows_text(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    // Match the Windows C runtime's text mode used by Luau's native print.
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        if let Some(text) = line.strip_suffix(b"\n") {
            output.write_all(text)?;
            output.write_all(b"\r\n")?;
        } else {
            output.write_all(line)?;
        }
    }
    Ok(())
}

#[test]
fn windows_text_mode_translates_each_lf_and_preserves_other_bytes() -> io::Result<()> {
    let mut output = Vec::new();
    write_windows_text(&mut output, b"first\n\r\n\xff\0last")?;
    assert_eq!(output, b"first\r\n\r\r\n\xff\0last");
    Ok(())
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

    let mut output = crate::cli_stdout::stdout();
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
                    &mut crate::cli_stdout::stdout(),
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
        Err(error) if ScriptExit::from_error(&error).is_some() || super::terminated() => {
            return Err(error);
        }
        Err(error) => writeln!(io::stderr().lock(), "{error}")?,
    }
    // A Ctrl-C belongs to its evaluation, not to a later failure.
    super::clear_interrupted();
    Ok(true)
}

// Keep table strings on one line. Luau's fixed-width hex escapes also
// preserve arbitrary bytes, including a NUL immediately followed by a digit.
fn quoted(text: &mlua::LuaString) -> String {
    let mut out = String::from("\"");
    for chunk in text.as_bytes().utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\0' => out.push_str("\\x00"),
                '\'' => out.push(c),
                _ => out.extend(c.escape_debug()),
            }
        }
        for byte in chunk.invalid() {
            write!(out, "\\x{byte:02x}").expect("writing to a String");
        }
    }
    out.push('"');
    out
}

fn field_number(value: impl Copy + Into<f64> + std::fmt::Display) -> String {
    match value.into() {
        f64::INFINITY => "1/0".into(),
        f64::NEG_INFINITY => "-1/0".into(),
        n if n.is_nan() => "0/0".into(),
        _ => value.to_string(),
    }
}

fn field_value(value: &Value) -> mlua::Result<String> {
    match value {
        Value::String(s) => Ok(quoted(s)),
        Value::Number(n) => Ok(field_number(*n)),
        Value::Vector(v) => Ok(format!(
            "_G.vector.create({}, {}, {})",
            field_number(v.x()),
            field_number(v.y()),
            field_number(v.z()),
        )),
        Value::Table(_) => Ok("{…}".to_owned()),
        other => scalar(other),
    }
}

fn field_key(key: &Value) -> mlua::Result<String> {
    if let Value::String(s) = key
        && let Ok(name) = s.to_str()
        && identifier(&name)
    {
        return Ok(name.to_owned());
    }
    Ok(format!("[{}]", field_value(key)?))
}

pub(super) fn render(value: &Value) -> mlua::Result<String> {
    let Value::Table(table) = value else {
        return scalar(value);
    };
    const MAX_FIELDS: usize = 16;
    let entries = table
        .pairs::<Value, Value>()
        .take(MAX_FIELDS + 1)
        .collect::<mlua::Result<Vec<_>>>()?;
    if entries.len() > MAX_FIELDS {
        return Ok("{…}".into());
    }

    let mut indexed = Vec::new();
    let mut keyed = Vec::new();
    for (key, value) in entries {
        let value = field_value(&value)?;
        if let Value::Integer(i) = key
            && i > 0
        {
            indexed.push((i, value));
        } else {
            keyed.push(format!("{} = {value}", field_key(&key)?));
        }
    }

    // Only the contiguous prefix from 1 can use implicit Luau indices.
    indexed.sort_unstable_by_key(|(index, _)| *index);
    let mut fields = Vec::new();
    for (offset, (index, value)) in indexed.into_iter().enumerate() {
        if index == (offset + 1) as mlua::Integer {
            fields.push(value);
        } else {
            fields.push(format!("[{index}] = {value}"));
        }
    }
    keyed.sort_unstable();
    fields.extend(keyed);
    Ok(format!("{{{}}}", fields.join(", ")))
}
