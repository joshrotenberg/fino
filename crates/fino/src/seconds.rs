//! Read a wait or timeout, which every option takes in seconds.
use std::time::Duration;

use mlua::Value;

/// The error for the option name that took milliseconds.
pub(crate) const REPLACED: &str = "timeout_ms was replaced by timeout, in seconds";

/// A positive, finite number of seconds. A value too large for a `Duration`
/// becomes the longest one, and a fraction of a nanosecond becomes one.
pub(crate) fn positive(value: &Value) -> Option<Duration> {
    let seconds = match *value {
        Value::Integer(seconds) => seconds as f64,
        Value::Number(seconds) => seconds,
        _ => return None,
    };
    (seconds.is_finite() && seconds > 0.0).then(|| {
        Duration::try_from_secs_f64(seconds)
            .unwrap_or(Duration::MAX)
            .max(Duration::from_nanos(1))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_seconds_keep_fractions_and_saturate() {
        for (value, expected) in [
            (Value::Integer(2), Duration::from_secs(2)),
            (Value::Number(0.25), Duration::from_millis(250)),
            (Value::Number(1e-12), Duration::from_nanos(1)),
            (Value::Number(1e300), Duration::MAX),
        ] {
            assert_eq!(positive(&value), Some(expected), "{value:?}");
        }
        for value in [
            Value::Nil,
            Value::Boolean(true),
            Value::Integer(0),
            Value::Integer(-1),
            Value::Number(-0.5),
            Value::Number(f64::NAN),
            Value::Number(f64::INFINITY),
        ] {
            assert_eq!(positive(&value), None, "{value:?}");
        }
    }
}
