//! Read the wall clock, and convert offset-qualified timestamps to and from
//! exact Unix milliseconds.
use std::time::SystemTime;

use ::time::{OffsetDateTime, format_description::well_known::Rfc3339};
use mlua::{Error, Lua, Table, Value};

use crate::InterruptHandle;

// 0000-01-01T00:00:00Z through 9999-12-31T23:59:59.999Z.
const MIN_MILLIS: i64 = -62_167_219_200_000;
const MAX_MILLIS: i64 = 253_402_300_799_999;
const NANOS_PER_MILLI: i128 = 1_000_000;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let module = lua.create_table()?;
    module.raw_set("now", lua.create_function(now)?)?;
    module.raw_set("parse_rfc3339", lua.create_function(parse_rfc3339)?)?;
    module.raw_set("format_rfc3339", lua.create_function(format_rfc3339)?)?;
    module.set_readonly(true);
    Ok(module)
}

/// The system clock in whole Unix milliseconds, rounded down.
fn now(_: &Lua, (): ()) -> mlua::Result<f64> {
    InterruptHandle::check_active()?;
    Ok(unix_millis(SystemTime::now()))
}

fn unix_millis(time: SystemTime) -> f64 {
    let millis = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i128 / NANOS_PER_MILLI,
        // Only a clock set before 1970 gets here.
        Err(error) => {
            -(error
                .duration()
                .as_nanos()
                .div_ceil(NANOS_PER_MILLI as u128) as i128)
        }
    };
    millis as f64
}

fn parse_rfc3339(_: &Lua, value: Value) -> mlua::Result<f64> {
    InterruptHandle::check_active()?;
    let Value::String(text) = value else {
        return Err(Error::runtime("time.parse_rfc3339 expects a string"));
    };
    let bytes = text.as_bytes();
    if bytes.len() > 29 {
        return Err(Error::runtime(
            "time.parse_rfc3339: timestamp exceeds 29 bytes",
        ));
    }
    if !matches!(bytes.get(10), Some(b'T' | b't')) {
        return Err(Error::runtime(
            "time.parse_rfc3339: expected a T date/time separator",
        ));
    }
    if bytes.get(17..19) == Some(b"60") {
        return Err(Error::runtime(
            "time.parse_rfc3339: leap seconds are unsupported",
        ));
    }
    if bytes.get(19) == Some(&b'.')
        && bytes
            .get(20..24)
            .is_some_and(|fraction| fraction.iter().all(u8::is_ascii_digit))
    {
        return Err(Error::runtime(
            "time.parse_rfc3339: expected at most three fractional digits",
        ));
    }
    let text = text
        .to_str()
        .map_err(|_| Error::runtime("time.parse_rfc3339: invalid UTF-8"))?;
    let datetime = OffsetDateTime::parse(&text, &Rfc3339)
        .map_err(|error| Error::runtime(format!("time.parse_rfc3339: {error}")))?;
    let millis = (datetime.unix_timestamp_nanos() / NANOS_PER_MILLI) as i64;
    if !(MIN_MILLIS..=MAX_MILLIS).contains(&millis) {
        return Err(Error::runtime(
            "time.parse_rfc3339: UTC year must be in 0000..9999",
        ));
    }
    Ok(millis as f64)
}

fn format_rfc3339(_: &Lua, value: Value) -> mlua::Result<String> {
    InterruptHandle::check_active()?;
    let millis = match value {
        Value::Integer(n) => n as f64,
        Value::Number(n) => n,
        _ => return Err(Error::runtime("time.format_rfc3339 expects a number")),
    };
    if millis.fract() != 0.0 || !(MIN_MILLIS as f64..=MAX_MILLIS as f64).contains(&millis) {
        return Err(Error::runtime(
            "time.format_rfc3339: expected integral Unix milliseconds in UTC years 0000..9999",
        ));
    }
    let datetime = OffsetDateTime::from_unix_timestamp_nanos(millis as i128 * NANOS_PER_MILLI)
        .map_err(Error::runtime)?;
    datetime.format(&Rfc3339).map_err(Error::runtime)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_system_time_rounds_down_to_whole_milliseconds() {
        for (nanos, after, before) in [
            (0, 0.0, 0.0),
            (1, 0.0, -1.0),
            (1_000_000, 1.0, -1.0),
            (1_999_999, 1.0, -2.0),
        ] {
            let offset = Duration::from_nanos(nanos);
            // Windows counts time in units of 100 ns.
            if cfg!(windows) && nanos % 100 != 0 {
                continue;
            }
            assert_eq!(unix_millis(SystemTime::UNIX_EPOCH + offset), after);
            assert_eq!(unix_millis(SystemTime::UNIX_EPOCH - offset), before);
        }
    }
}
