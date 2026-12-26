//! Untyped options of third-party drivers.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::time::Duration;

use crate::config::{DriverConfig, parse_duration};
use crate::error::ConnectError;

/// Reads the untyped options of a third-party driver
/// ([`DriverConfig::Other`]), so that
/// keys the driver doesn't know are reported instead of silently ignored.
///
/// ```ignore
/// let mut opts = DriverOptions::new(&config.driver);
/// let busy = opts.duration("busy_timeout")?.unwrap_or(Duration::from_secs(5));
/// opts.finish()?; // errors on any key not read above
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct DriverOptions<'a> {
    remaining: BTreeMap<&'a str, &'a str>,
}

impl<'a> DriverOptions<'a> {
    /// Starts reading `driver`'s options; there are none unless it is
    /// [`DriverConfig::Other`].
    pub fn new(driver: &'a DriverConfig) -> Self {
        let remaining = match driver {
            DriverConfig::Other { options, .. } => options
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect(),
            _ => BTreeMap::new(),
        };
        Self { remaining }
    }

    /// Takes a string option.
    pub fn string(&mut self, key: &str) -> Option<&'a str> {
        self.remaining.remove(key)
    }

    /// Takes a duration option (see [`parse_duration`]).
    pub fn duration(&mut self, key: &str) -> Result<Option<Duration>, ConnectError> {
        self.parse(key, parse_duration)
    }

    /// Takes a boolean option (`true`/`false`, `on`/`off`, `yes`/`no`,
    /// `1`/`0`).
    pub fn bool(&mut self, key: &str) -> Result<Option<bool>, ConnectError> {
        let Some(value) = self.string(key) else {
            return Ok(None);
        };
        let value = value.trim();
        let is_one_of = |words: [&str; 4]| words.iter().any(|w| value.eq_ignore_ascii_case(w));

        if is_one_of(["true", "on", "1", "yes"]) {
            return Ok(Some(true));
        }

        if is_one_of(["false", "off", "0", "no"]) {
            return Ok(Some(false));
        }

        Err(ConnectError::InvalidOption {
            key: key.to_owned(),
            message: "expected a boolean (`true`/`false`, `on`/`off`, `yes`/`no`, `1`/`0`)".into(),
        })
    }

    /// Takes an option and parses it with `parse`, whose error becomes the
    /// [`ConnectError::InvalidOptionValue`] source.
    ///
    /// The parser's error is shown as it is, so it should not quote the text,
    /// which may be a secret that ended up in the wrong place.
    pub fn parse<T, E>(
        &mut self,
        key: &str,
        parse: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<Option<T>, ConnectError>
    where
        E: StdError + Send + Sync + 'static,
    {
        self.string(key)
            .map(|v| parse(v).map_err(|source| ConnectError::invalid_option_value(key, source)))
            .transpose()
    }

    /// Fails on the first option nobody took.
    pub fn finish(self) -> Result<(), ConnectError> {
        match self.remaining.into_keys().next() {
            None => Ok(()),
            Some(key) => Err(ConnectError::InvalidOption {
                key: key.to_owned(),
                message: "unknown option for this driver".into(),
            }),
        }
    }
}
