//! The config structs as aquifer config types.
//!
//! aquifer's derive describes a field by its Rust type, which is not always
//! what the field is read from: a duration is text, and [`DbConfig`] reads its
//! serialized form by hand. Such a struct takes its schema and defaults from a
//! private one that has the fields as they are written, and reads through its
//! own serde implementation.

#[cfg(test)]
mod tests;

use ::aquifer::schema::{ConfigSchema, DescribedValue, ValueSchema, config_value_schema};
use ::aquifer::{Config, DefaultSpec, codec_via_serde};
use serde::Deserialize;

use super::db::Raw;
use super::{DbConfig, JournalMode, PoolConfig, PostgresOptions, SqliteOptions};

/// Implements `Config` for each type with the schema and defaults of its
/// written form.
macro_rules! described_as {
    ($($config:ident => $written:ident),+ $(,)?) => {
        $(
            codec_via_serde!($config);

            impl Config for $config {
                const NAME: &'static str = stringify!($config);
                const DEFAULTS: DefaultSpec = $written::DEFAULTS;
                const SCHEMA: ConfigSchema = $written::SCHEMA;
            }

            impl DescribedValue for $config {
                fn describe() -> ValueSchema {
                    config_value_schema::<Self>()
                }
            }
        )+
    };
}

described_as!(
    DbConfig => Raw,
    PoolConfig => WrittenPool,
    PostgresOptions => WrittenPostgres,
    SqliteOptions => WrittenSqlite,
);

impl DescribedValue for JournalMode {
    fn describe() -> ValueSchema {
        ValueSchema::Enum {
            name: "JournalMode",
            variants: Self::ALL.map(Self::as_str).to_vec(),
        }
    }
}

/// Pool sizing and timeouts. A duration is text such as `"500ms"`, `"5s"`,
/// `"2m"` or `"1h"`, or `"off"` for none.
#[derive(Deserialize, Config)]
#[expect(dead_code, reason = "only its schema and defaults are used")]
struct WrittenPool {
    /// The most connections open at once.
    #[config(default = "10")]
    max_size: u32,
    /// Idle connections to keep open, if the pool supports it.
    min_idle: Option<u32>,
    /// How long to wait for a connection (including connecting) before
    /// failing. `"off"` waits forever.
    #[config(default = "30s")]
    acquire_timeout: Option<String>,
    /// Idle connections older than this are closed.
    #[config(default = "10m")]
    idle_timeout: Option<String>,
    /// Connections older than this are closed when returned.
    #[config(default = "30m")]
    max_lifetime: Option<String>,
    /// Statements that run this long or longer are reported as warnings.
    slow_statement: Option<String>,
}

/// Options of the Postgres drivers. A duration is text such as `"500ms"`,
/// `"5s"`, `"2m"` or `"1h"`, or `"off"` for none.
#[derive(Deserialize, Config)]
#[expect(dead_code, reason = "only its schema and defaults are used")]
struct WrittenPostgres {
    /// Reported in `pg_stat_activity`. Overrides the URL's.
    application_name: Option<String>,
    /// How long opening one connection may take. Overrides the URL's.
    connect_timeout: Option<String>,
    /// Server-side prepared statements kept per connection (an LRU). `0`
    /// prepares every query anew. Default: the driver's (256).
    statement_cache_size: Option<usize>,
}

/// SQLite options. A duration is text such as `"500ms"`, `"5s"`, `"2m"` or
/// `"1h"`, or `"off"` for none.
#[derive(Deserialize, Config)]
#[expect(dead_code, reason = "only its schema and defaults are used")]
struct WrittenSqlite {
    /// How long a statement waits for another connection's lock.
    #[config(default = "5s")]
    busy_timeout: Option<String>,
    /// `PRAGMA foreign_keys`, so references are enforced as in Postgres.
    #[config(default = "true")]
    foreign_keys: bool,
    /// `PRAGMA journal_mode`, e.g. `wal` for concurrent readers. Default:
    /// SQLite's.
    journal_mode: Option<JournalMode>,
    /// Prepared statements kept per connection (an LRU). `0` prepares every
    /// query anew. Default: the driver's (128).
    statement_cache_size: Option<usize>,
}
