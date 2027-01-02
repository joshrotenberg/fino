use mlua::{Error, Function, Lua, LuaString, Table, Value};

fn invalid(message: &str) -> Error {
    Error::runtime(format!("@lune/process.exec: {message}"))
}

fn argv(lua: &Lua, program: Value, arguments: Value) -> mlua::Result<Table> {
    let Value::String(program) = program else {
        return Err(invalid("program must be a string"));
    };
    if program.as_bytes().is_empty() {
        return Err(invalid("program must be nonempty"));
    }
    let argv = lua.create_sequence_from([program])?;
    let arguments = match arguments {
        Value::Nil => return Ok(argv),
        Value::Table(arguments) => arguments,
        _ => return Err(invalid("arguments must be a dense string sequence")),
    };
    let length = arguments.raw_len();
    let mut count = 0;
    for pair in arguments.pairs::<Value, Value>() {
        let (index, value) = pair?;
        let (Value::Integer(index), Value::String(value)) = (index, value) else {
            return Err(invalid("arguments must be a dense string sequence"));
        };
        if index < 1 || index > length as mlua::Integer {
            return Err(invalid("arguments must be a dense string sequence"));
        }
        argv.raw_set(index + 1, value)?;
        count += 1;
    }
    if count != length {
        return Err(invalid("arguments must be a dense string sequence"));
    }
    Ok(argv)
}

fn is_default(value: &Value) -> bool {
    matches!(value, Value::String(text) if text.as_bytes().as_ref() == b"default")
}

fn option_key(value: Value) -> mlua::Result<LuaString> {
    let Value::String(key) = value else {
        return Err(invalid("option keys must be strings"));
    };
    Ok(key)
}

fn input(lua: &Lua, stdio: Value) -> mlua::Result<Option<LuaString>> {
    if is_default(&stdio) {
        return Ok(None);
    }
    let Value::Table(stdio) = stdio else {
        return Err(invalid(
            "stdio must use default capture or a capture options table",
        ));
    };
    let mut input = None;
    for pair in stdio.pairs::<Value, Value>() {
        let (key, value) = pair?;
        match option_key(key)?.as_bytes().as_ref() {
            b"stdin" => {
                input = Some(match value {
                    Value::String(data) => data,
                    Value::Buffer(data) => lua.create_string(data.to_vec())?,
                    _ => return Err(invalid("stdio.stdin must be a string or buffer")),
                });
            }
            b"stdout" | b"stderr" if is_default(&value) => {}
            b"stdout" | b"stderr" => {
                return Err(invalid("stdout and stderr only support default capture"));
            }
            _ => return Err(invalid("unknown stdio option")),
        }
    }
    Ok(input)
}

fn options(lua: &Lua, value: Value) -> mlua::Result<Table> {
    let run = lua.create_table_from([("stdout", "capture"), ("stderr", "capture")])?;
    let options = match value {
        Value::Nil => return Ok(run),
        Value::Table(options) => options,
        _ => return Err(invalid("options must be a table")),
    };
    for pair in options.pairs::<Value, Value>() {
        let (key, value) = pair?;
        match option_key(key)?.as_bytes().as_ref() {
            b"cwd" => {
                let Value::String(cwd) = value else {
                    return Err(invalid("cwd must be a string"));
                };
                run.raw_set("cwd", cwd)?;
            }
            b"env" => {
                let Value::Table(env) = value else {
                    return Err(invalid("env must be a string-to-string table"));
                };
                for pair in env.pairs::<Value, Value>() {
                    if !matches!(pair?, (Value::String(_), Value::String(_))) {
                        return Err(invalid("env must be a string-to-string table"));
                    }
                }
                run.raw_set("env", env)?;
            }
            b"stdio" => run.raw_set("input", input(lua, value)?)?,
            b"shell" => return Err(invalid("the shell option is outside the capture subset")),
            _ => return Err(invalid("unknown exec option")),
        }
    }
    Ok(run)
}

pub(super) fn exec(
    lua: &Lua,
    run: &Function,
    (program, arguments, opts): (Value, Value, Value),
) -> mlua::Result<Table> {
    let argv = argv(lua, program, arguments)?;
    let run_options = options(lua, opts)?;
    let captured: Table = run.call((argv, run_options))?;
    let signaled = captured.raw_get::<Option<i32>>("signal")?.is_some();
    let stderr: Option<LuaString> = captured.raw_get("stderr")?;
    let (code, ok) = if signaled {
        // Lune 0.11.2 treats captured stderr as failure when no exit code exists.
        let ok = stderr
            .as_ref()
            .is_none_or(|bytes| bytes.as_bytes().is_empty());
        (i32::from(!ok), ok)
    } else {
        (
            captured.raw_get::<i32>("status")?,
            captured.raw_get::<bool>("success")?,
        )
    };
    let result = lua.create_table()?;
    result.raw_set("code", code)?;
    result.raw_set("ok", ok)?;
    for (stream, captured) in [("stdout", captured.raw_get("stdout")?), ("stderr", stderr)] {
        let bytes = match captured {
            Some(bytes) => bytes,
            None => lua.create_string([])?,
        };
        result.raw_set(stream, bytes)?;
    }
    Ok(result)
}
