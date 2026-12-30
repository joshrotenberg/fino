//! Read a wait or timeout, which every option takes in seconds.
use std::time::Duration;

use mlua::Value;

/// The error for the option name that took milliseconds.
pub(crate) const REPLACED: &str = "timeout_ms was replaced by timeout, in seconds";

/// A positive, finite number of seconds. A value too large for a `Duration`
/// becomes the longest one, and a fraction of a nanosecond becomes one.
pub(crate) fn positive(value: &Value) -> Option<Duration> {
    let seconds = finite(value).filter(|seconds| *seconds > 0.0)?;
    Some(saturate(seconds).max(Duration::from_nanos(1)))
}

/// Like [`positive`], for a wait that can also be zero.
#[cfg(feature = "sqlite")]
pub(crate) fn zero_or_more(value: &Value) -> Option<Duration> {
    let seconds = finite(value).filter(|seconds| *seconds >= 0.0)?;
    Some(saturate(seconds))
}

fn finite(value: &Value) -> Option<f64> {
    match *value {
        Value::Integer(seconds) => Some(seconds as f64),
        Value::Number(seconds) => Some(seconds).filter(|seconds| seconds.is_finite()),
        _ => None,
    }
}

fn saturate(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX)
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

    #[cfg(feature = "sqlite")]
    #[test]
    fn a_wait_can_be_zero_but_not_negative() {
        for (value, expected) in [
            (Value::Integer(0), Some(Duration::ZERO)),
            (Value::Number(-0.0), Some(Duration::ZERO)),
            (Value::Number(0.25), Some(Duration::from_millis(250))),
            (Value::Number(1e300), Some(Duration::MAX)),
            (Value::Number(-0.5), None),
            (Value::Number(f64::NAN), None),
            (Value::Nil, None),
        ] {
            assert_eq!(zero_or_more(&value), expected, "{value:?}");
        }
    }
}
