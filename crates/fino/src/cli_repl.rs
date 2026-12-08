use std::io::{self, BufRead, IsTerminal, Write};

use fino::{
    InterruptHandle, Repl, ReplInput,
    mlua::{self, Function, Lua, MultiValue, Value},
};

// Luau's print buffers C stdout when piped. Use the same stream as the prompt
// and result printer so a caller can read each response before sending the next.
pub(super) fn install_print(lua: &Lua) -> mlua::Result<()> {
    let tostring: Function = lua.globals().get("tostring")?;
    let print = lua.create_function(move |_, values: MultiValue| {
        let mut stdout = io::stdout().lock();
        for (i, value) in values.into_iter().enumerate() {
            let text: mlua::LuaString = tostring.call(value)?;
            if i != 0 {
                stdout.write_all(b"\t")?;
            }
            stdout.write_all(&text.as_bytes())?;
        }
        writeln!(stdout)?;
        stdout.flush()?;
        Ok(())
    })?;
    lua.globals().set("print", print)
}

pub(super) fn run(repl: &mut Repl, interrupt: &InterruptHandle) -> mlua::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = io::stdout().lock();
    let terminal = input.is_terminal() && output.is_terminal();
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
        if input.read_until(b'\n', &mut source)? == 0 {
            if source.is_empty() {
                return Ok(());
            }
            if !terminal {
                return Err(mlua::Error::runtime("incomplete REPL form at end of input"));
            }
            writeln!(output)?;
            source.clear();
            continue;
        }
        match std::str::from_utf8(&source) {
            Err(e) => eprintln!("<repl>: invalid UTF-8 at byte {}", e.valid_up_to() + 1),
            Ok(text) => match interrupt.run(|| repl.eval(text)) {
                Ok(ReplInput::Incomplete) => continue,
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
                Err(error) => eprintln!("{error}"),
            },
        }
        source.clear();
    }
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

fn render(value: &Value) -> mlua::Result<String> {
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
