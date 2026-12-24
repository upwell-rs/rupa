//! The typed options of rupa's own drivers.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::duration;
use super::secret::redact_url;

/// Options of both Postgres drivers. Most connection settings go in the URL
/// (`?sslmode=..&options=..`); these are the ones worth naming.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "aquifer", derive(::aquifer::Config))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct PostgresOptions {
    /// Reported in `pg_stat_activity`. Overrides the URL's.
    pub application_name: Option<String>,
    /// How long opening one connection may take. Overrides the URL's.
    #[serde(with = "duration")]
    pub connect_timeout: Option<Duration>,
    /// Server-side prepared statements kept per connection (an LRU). `0`
    /// prepares every query anew. Default: the driver's (256).
    pub statement_cache_size: Option<usize>,
}

impl PostgresOptions {
    /// Sets [`application_name`](Self::application_name).
    pub fn application_name(mut self, name: impl Into<String>) -> Self {
        self.application_name = Some(name.into());
        self
    }

    /// Sets [`connect_timeout`](Self::connect_timeout).
    pub fn connect_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Sets [`statement_cache_size`](Self::statement_cache_size).
    pub fn statement_cache_size(mut self, capacity: Option<usize>) -> Self {
        self.statement_cache_size = capacity;
        self
    }
}

/// SQLite options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "aquifer", derive(::aquifer::Config))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct SqliteOptions {
    /// How long a statement waits for another connection's lock. Default: 5 s.
    #[serde(with = "duration")]
    #[cfg_attr(feature = "aquifer", config(default = "5s"))]
    pub busy_timeout: Option<Duration>,
    /// `PRAGMA foreign_keys`, so references are enforced as in Postgres.
    /// Default: on.
    #[cfg_attr(feature = "aquifer", config(default = "true"))]
    pub foreign_keys: bool,
    /// `PRAGMA journal_mode`, e.g. `wal` for concurrent readers. Default:
    /// SQLite's.
    pub journal_mode: Option<String>,
    /// Prepared statements kept per connection (an LRU). `0` prepares every
    /// query anew. Default: the driver's (128).
    pub statement_cache_size: Option<usize>,
}

impl Default for SqliteOptions {
    fn default() -> Self {
        Self {
            busy_timeout: Some(Duration::from_secs(5)),
            foreign_keys: true,
            journal_mode: None,
            statement_cache_size: None,
        }
    }
}

impl SqliteOptions {
    /// Sets [`busy_timeout`](Self::busy_timeout).
    pub fn busy_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.busy_timeout = timeout;
        self
    }

    /// Sets [`foreign_keys`](Self::foreign_keys).
    pub fn foreign_keys(mut self, on: bool) -> Self {
        self.foreign_keys = on;
        self
    }

    /// Sets [`journal_mode`](Self::journal_mode).
    pub fn journal_mode(mut self, mode: impl Into<String>) -> Self {
        self.journal_mode = Some(mode.into());
        self
    }

    /// Sets [`statement_cache_size`](Self::statement_cache_size).
    pub fn statement_cache_size(mut self, capacity: Option<usize>) -> Self {
        self.statement_cache_size = capacity;
        self
    }
}

/// The database a `sqlite:` URL names, as every SQLite driver reads it:
///
/// | URL | database |
/// |---|---|
/// | `sqlite::memory:`, `sqlite://:memory:` | a private in-memory database (pools keep exactly one connection) |
/// | `sqlite://data/app.db`, `sqlite:data/app.db` | a file, relative to the working directory |
/// | `sqlite:///var/lib/app.db`, `sqlite://C:/data/app.db` | an absolute path |
///
/// A `?mode=` query parameter sets how a file is opened: `rwc` (read-write,
/// create if missing; the default), `rw`, or `ro`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqliteTarget {
    /// A private in-memory database.
    Memory,
    /// A database file.
    File {
        /// Its path.
        path: std::path::PathBuf,
        /// How to open it.
        mode: OpenMode,
    },
}

/// How a database file is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OpenMode {
    /// Read-only.
    ReadOnly,
    /// Read-write; the file must exist.
    ReadWrite,
    /// Read-write, created if missing.
    #[default]
    ReadWriteCreate,
}

/// A URL [`SqliteTarget::parse`] cannot read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SqliteUrlError {
    /// The URL's scheme is not `sqlite:`.
    #[error("`{url}` is not a sqlite: URL")]
    NotSqlite {
        /// The URL, its password redacted.
        url: String,
    },
    /// The URL names no database.
    #[error("missing database path (use `sqlite::memory:` for memory)")]
    MissingPath,
    /// A query parameter other than `mode=ro`, `mode=rw` or `mode=rwc`.
    #[error("unsupported URL parameter `{parameter}`")]
    UnsupportedParameter {
        /// The parameter, as written.
        parameter: String,
    },
}

impl SqliteTarget {
    /// Parses a `sqlite:` URL; see the [type docs](Self).
    pub fn parse(url: &str) -> Result<Self, SqliteUrlError> {
        let rest = url
            .get(..7)
            .filter(|s| s.eq_ignore_ascii_case("sqlite:"))
            .map(|_| &url[7..])
            .ok_or_else(|| SqliteUrlError::NotSqlite {
                url: redact_url(url).into_owned(),
            })?;
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        if path == ":memory:" {
            return Ok(SqliteTarget::Memory);
        }

        if path.is_empty() {
            return Err(SqliteUrlError::MissingPath);
        }

        let mut mode = OpenMode::default();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            mode = match pair {
                "mode=ro" => OpenMode::ReadOnly,
                "mode=rw" => OpenMode::ReadWrite,
                "mode=rwc" => OpenMode::ReadWriteCreate,
                other => {
                    return Err(SqliteUrlError::UnsupportedParameter {
                        parameter: other.to_owned(),
                    });
                }
            };
        }

        Ok(SqliteTarget::File {
            path: std::path::PathBuf::from(path),
            mode,
        })
    }
}

/// MySQL options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "aquifer", derive(::aquifer::Config))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct MySqlOptions {
    /// Server-side prepared statements kept per connection (an LRU, kept by
    /// the `mysql` crate). Default: the crate's (32).
    pub statement_cache_size: Option<usize>,
    /// Statements run on every new connection, e.g.
    /// `"SET time_zone = '+00:00'"`.
    pub init: Vec<String>,
}

impl MySqlOptions {
    /// Sets [`statement_cache_size`](Self::statement_cache_size).
    pub fn statement_cache_size(mut self, capacity: Option<usize>) -> Self {
        self.statement_cache_size = capacity;
        self
    }

    /// Sets [`init`](Self::init).
    pub fn init(mut self, statements: impl IntoIterator<Item = String>) -> Self {
        self.init = statements.into_iter().collect();
        self
    }
}
