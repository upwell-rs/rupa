//! [`ConnectError`]: why a configuration gave no connection pool.

use std::error::Error as StdError;

use super::DatabaseError;

/// Why a [`DbConfig`](crate::config::DbConfig) could not be turned into a
/// connection pool.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum ConnectError {
    /// `driver` names no registered driver.
    #[error(
        "no driver named `{name}` is registered (registered: {})",
        registered(available)
    )]
    UnknownDriver {
        /// The requested name.
        name: String,
        /// Registered drivers, as `name (schemes)`.
        available: Vec<String>,
    },
    /// No registered driver accepts the URL's scheme.
    #[error(
        "no registered driver accepts `{scheme}:` URLs (registered: {})",
        registered(available)
    )]
    UnknownScheme {
        /// The URL's scheme.
        scheme: String,
        /// Registered drivers, as `name (schemes)`.
        available: Vec<String>,
    },
    /// The URL has no scheme, so no driver can be chosen for it.
    #[error("`{url}` has no scheme (expected e.g. `postgres://..` or `sqlite:..`)")]
    MissingScheme {
        /// The URL, its password redacted.
        url: String,
    },
    /// The configured driver does not accept the URL's scheme.
    #[error(
        "driver `{driver}` does not accept `{scheme}:` URLs (it accepts: {})",
        accepted.join(", ")
    )]
    SchemeNotAccepted {
        /// The configured driver.
        driver: String,
        /// The URL's scheme.
        scheme: String,
        /// The schemes the driver accepts.
        accepted: &'static [&'static str],
    },
    /// The driver's URL parser refused the URL; its error is the
    /// [`source`](StdError::source) ([`ConnectError::invalid_url`]).
    #[error("invalid database URL: {0}")]
    InvalidUrl(#[source] Box<dyn StdError + Send + Sync>),
    /// A pool setting or driver option is invalid or unknown.
    #[error("invalid database option `{key}`: {message}")]
    InvalidOption {
        /// The option's key.
        key: String,
        /// What is wrong with it.
        message: String,
    },
    /// The parser of an option refused its value; the parser's error is the
    /// source ([`ConnectError::invalid_option_value`]).
    #[error("invalid database option `{key}`: {source}")]
    InvalidOptionValue {
        /// The option's key.
        key: String,
        /// The parser's error.
        #[source]
        source: Box<dyn StdError + Send + Sync>,
    },
    /// The driver could not open its first connection.
    #[error("could not connect: {0}")]
    Connect(#[source] DatabaseError),
}

impl ConnectError {
    /// The driver's URL parser refused the URL with `source`.
    pub fn invalid_url(source: impl StdError + Send + Sync + 'static) -> Self {
        ConnectError::InvalidUrl(Box::new(source))
    }

    /// The parser of option `key` refused its value with `source`.
    pub fn invalid_option_value(
        key: impl Into<String>,
        source: impl StdError + Send + Sync + 'static,
    ) -> Self {
        ConnectError::InvalidOptionValue {
            key: key.into(),
            source: Box::new(source),
        }
    }
}

fn registered(available: &[String]) -> String {
    if available.is_empty() {
        return "none; enable a driver feature of `rupa` (sqlite, postgres, mysql, ..)".to_owned();
    }

    available.join(", ")
}
