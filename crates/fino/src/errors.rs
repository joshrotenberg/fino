//! The text a script sees when it prints a native error it caught.
use mlua::{Error, Lua, Value, ffi};

use crate::scoped_call;

// mlua appends this and one tab-indented line per frame to a Luau error
// message that passes through a native function. `stdlib/task.luau` does the
// same with the frames of a failed task.
const TRACEBACK: &str = "\nstack traceback:\n";

/// Give native errors a one-line `tostring` in this VM.
///
/// A function implemented in Rust raises an error value. By default its text
/// starts with `runtime error:` and ends with a stack traceback, also when a
/// script caught the error and handles it. After this call `tostring`,
/// `print` and string interpolation give the message alone. A message that
/// itself has several lines keeps them, except lines at its end that have the
/// form of a traceback.
///
/// Only the text changes. The error value stays the same [`mlua::Error`], so
/// a host still downcasts it to types such as
/// [`DeadlineExceeded`](crate::DeadlineExceeded), and the `Display` text of
/// an error that reaches the host keeps its prefix and traceback. A Rust
/// panic that a script caught is the exception: printing it raises the panic
/// again.
///
/// The `fino` command calls this for its VMs. A VM that a host creates keeps
/// the full text unless the host calls it.
pub fn shorten_caught_errors(lua: &Lua) -> mlua::Result<()> {
    let text = lua.create_function(|_, value: Value| match value {
        Value::Error(error) => Ok(message(&error)),
        value => value.to_string(),
    })?;
    // Every native error in a VM shares one metatable. Reach it through a
    // sample, because Luau code cannot read it.
    let sample = Value::Error(Box::new(Error::runtime("sample")));
    // SAFETY: exec_raw locks this VM and runs the closure in a protected call
    // whose stack slots are the sample and the function. It needs two more
    // slots, which every call has. The closure owns nothing to drop.
    unsafe {
        lua.exec_raw::<()>((sample, text), |state| {
            if ffi::lua_getmetatable(state, 1) != 0 {
                ffi::lua_pushvalue(state, 2);
                ffi::lua_rawsetfield(state, -2, c"__tostring".as_ptr());
            }
            ffi::lua_settop(state, 0);
        })
    }
}

/// The message of an error, without the `runtime error:` prefix and the
/// tracebacks. Other kinds, such as `syntax error:`, keep their name.
pub(crate) fn message(error: &Error) -> String {
    match error {
        Error::CallbackError { cause, .. } => message(cause),
        Error::RuntimeError(text) => without_traceback(text).to_owned(),
        Error::WithContext { context, cause } => format!("{context}: {}", message(cause)),
        Error::BadArgument { cause, .. } => {
            let full = error.to_string();
            match full.strip_suffix(&cause.to_string()) {
                Some(argument) => format!("{argument}{}", message(cause)),
                None => full,
            }
        }
        // A table that a script raised, in an error that gained context.
        _ => match scoped_call::reported(error) {
            Some(error) => message(error),
            None => error.to_string(),
        },
    }
}

/// Remove the tracebacks that end `text`. The words elsewhere in a message
/// stay, because lines without a tab follow them.
fn without_traceback(mut text: &str) -> &str {
    while let Some((message, frames)) = text.rsplit_once(TRACEBACK)
        && frames.lines().all(|line| line.starts_with('\t'))
    {
        text = message;
    }
    text
}

#[cfg(test)]
mod tests {
    use mlua::ErrorContext;

    use super::*;
    use crate::DeadlineExceeded;

    fn callback(cause: Error) -> Error {
        Error::CallbackError {
            traceback: "stack traceback:\n\t[C]: in ?".to_owned(),
            cause: cause.into(),
        }
    }

    #[test]
    fn the_message_leaves_out_wrappers_and_keeps_the_rest() {
        let traced = "main.luau:3: broken\nstack traceback:\n\t[C]: in ?\n\tmain.luau:3";
        let argument = Error::BadArgument {
            to: Some("decode".to_owned()),
            pos: 1,
            name: None,
            cause: Error::runtime("expected text").into(),
        };
        for (error, expected) in [
            (Error::runtime("broken"), "broken"),
            (callback(callback(Error::runtime("broken"))), "broken"),
            (callback(Error::runtime(traced)), "main.luau:3: broken"),
            (
                callback(Error::runtime(traced)).context("stage 2"),
                "stage 2: main.luau:3: broken",
            ),
            (
                callback(argument),
                "bad argument #1 to `decode`: expected text",
            ),
            (
                callback(Error::external(DeadlineExceeded)),
                "evaluation deadline exceeded",
            ),
            (
                Error::runtime(format!("{traced}\nstack traceback:\n\t[C]: in ?")),
                "main.luau:3: broken",
            ),
            (
                Error::runtime("two\nstack traceback:\nlines"),
                "two\nstack traceback:\nlines",
            ),
            (
                Error::SyntaxError {
                    message: "main.luau:1: expected 'end'".to_owned(),
                    incomplete_input: false,
                },
                "syntax error: main.luau:1: expected 'end'",
            ),
        ] {
            assert_eq!(message(&error), expected, "{error:?}");
        }
    }

    #[test]
    fn a_raised_table_with_context_reads_as_its_message() -> mlua::Result<()> {
        let lua = Lua::new();
        let raise = lua
            .load("error(setmetatable({}, {__tostring = function() return 'refused' end}))")
            .into_function()?;
        let error = scoped_call::call::<()>(&lua, &raise, ())
            .unwrap_err()
            .context("cleanup failed");
        assert_eq!(message(&error), "cleanup failed: refused");
        Ok(())
    }
}
