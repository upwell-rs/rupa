//! Durations in configuration: a number of milliseconds, or `"500ms"`,
//! `"5s"`, `"2m"`, `"1h"`; `"off"` (or null) for none.

use std::num::ParseFloatError;
use std::time::{Duration, TryFromFloatSecsError};

use serde::de::{self, IgnoredAny};
use serde::{Deserialize, Deserializer, Serializer};

// Durations
// ---------------------------------------------------------------------------

/// Text [`parse_duration`] cannot read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DurationError {
    /// The text does not start with a number.
    #[error("invalid duration `{text}`: {source}")]
    Number {
        /// The text, trimmed.
        text: String,
        /// Why the number was refused.
        #[source]
        source: ParseFloatError,
    },
    /// The unit is not `ms`, `s`, `m`, `min` or `h`.
    #[error("unknown duration unit `{unit}` in `{text}`")]
    Unit {
        /// The text, trimmed.
        text: String,
        /// The unit, as written.
        unit: String,
    },
    /// The number is negative, or too large for a [`Duration`].
    #[error("invalid duration `{text}`: {source}")]
    Range {
        /// The text, trimmed.
        text: String,
        /// Why the number does not fit.
        #[source]
        source: TryFromFloatSecsError,
    },
}

/// Parses a duration: a number of milliseconds, or a number with a unit
/// (`ms`, `s`, `m`, `h`), e.g. `"250ms"`, `"30s"`, `"1.5s"`, `"10m"`.
pub fn parse_duration(s: &str) -> Result<Duration, DurationError> {
    let s = s.trim();
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (number, unit) = s.split_at(split);
    let number: f64 = number.parse().map_err(|source| DurationError::Number {
        text: s.to_owned(),
        source,
    })?;
    let seconds = match unit.trim() {
        "" | "ms" => number / 1000.0,
        "s" => number,
        "m" | "min" => number * 60.0,
        "h" => number * 3600.0,
        other => {
            return Err(DurationError::Unit {
                text: s.to_owned(),
                unit: other.to_owned(),
            });
        }
    };

    Duration::try_from_secs_f64(seconds).map_err(|source| DurationError::Range {
        text: s.to_owned(),
        source,
    })
}

/// Formats a duration the way [`parse_duration`] reads it.
pub fn format_duration(d: Duration) -> String {
    match d.as_millis() {
        _ if !d.subsec_nanos().is_multiple_of(1_000_000) => format!("{}s", d.as_secs_f64()),
        ms if ms % 3_600_000 == 0 && ms > 0 => format!("{}h", ms / 3_600_000),
        ms if ms % 60_000 == 0 && ms > 0 => format!("{}m", ms / 60_000),
        ms if ms % 1000 == 0 && ms > 0 => format!("{}s", ms / 1000),
        ms => format!("{ms}ms"),
    }
}

/// One serde `with` module per duration option, so that the error for a
/// refused value names the option.
macro_rules! duration_options {
    ($($option:ident),+ $(,)?) => {
        $(
            /// Reads and writes the option of this name.
            pub(super) mod $option {
                use std::time::Duration;

                use serde::Deserializer;

                use super::read;
                pub(in crate::config) use super::serialize;

                /// Reads the option; see [`read`].
                pub(in crate::config) fn deserialize<'de, D: Deserializer<'de>>(
                    d: D,
                ) -> Result<Option<Duration>, D::Error> {
                    read(d, stringify!($option))
                }
            }
        )+
    };
}

duration_options!(
    acquire_timeout,
    idle_timeout,
    max_lifetime,
    connect_timeout,
    busy_timeout,
);

/// Serializes `Option<Duration>` as `"30s"` or null.
pub(super) fn serialize<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
    match d {
        Some(d) => s.serialize_str(&format_duration(*d)),
        None => s.serialize_none(),
    }
}

/// A duration as configured: milliseconds, or text.
#[derive(Deserialize)]
#[serde(untagged)]
enum Repr {
    Millis(u64),
    Text(String),
    Other(IgnoredAny),
}

/// Reads the duration `option` from `"30s"`, milliseconds, `"off"` or null.
///
/// The parser's error is left out: it quotes the text, which may be a secret
/// that ended up in the wrong place.
fn read<'de, D: Deserializer<'de>>(d: D, option: &str) -> Result<Option<Duration>, D::Error> {
    let refused = || {
        de::Error::custom(format_args!(
            "invalid `{option}`: expected a duration such as \"500ms\", \"5s\", \"2m\", \"1h\" \
             or \"off\", or a number of milliseconds"
        ))
    };

    match Option::<Repr>::deserialize(d)? {
        None => Ok(None),
        Some(Repr::Millis(ms)) => Ok(Some(Duration::from_millis(ms))),
        Some(Repr::Text(s)) if matches!(s.trim(), "off" | "none" | "never") => Ok(None),
        Some(Repr::Text(s)) => parse_duration(&s).map(Some).map_err(|_| refused()),
        Some(Repr::Other(_)) => Err(refused()),
    }
}
