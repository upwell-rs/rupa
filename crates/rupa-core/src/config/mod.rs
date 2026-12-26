//! Database configuration, shared by every driver.
//!
//! A [`DbConfig`] says which database to connect to and how to pool
//! connections: shared fields (`url`, `pool`, `qualifier`) plus a
//! [`DriverConfig`], an enum with one variant per driver and that driver's
//! typed options. It is plain data, deserializable with serde (from TOML, or
//! a DI framework's configuration), and the
//! [`Registry`](crate::registry::Registry) turns it into a
//! [`Database`](crate::registry::Database) with whichever drivers are
//! compiled in. The variants exist whether or not their driver is compiled
//! in, so one configuration format serves every build.
//!
//! In serialized form the driver is a flattened tag, `driver`, and its
//! options sit next to the shared fields:
//!
//! ```toml
//! [database]
//! url = "sqlite://data/app.db"
//! driver = "sqlite"               # optional: inferred from the URL scheme
//! busy_timeout = "2s"             # SqliteOptions
//! journal_mode = "wal"            # a JournalMode
//!
//! [database.pool]
//! max_size = 16
//! acquire_timeout = "5s"          # a number of milliseconds, or "500ms", "5s", "2m", "1h"
//! idle_timeout = "10m"
//! max_lifetime = "off"            # "off" (or null) disables a timeout
//! slow_statement = "500ms"        # off by default; needs the tracing or log feature
//! ```
//!
//! | `driver` | variant | options | cargo feature of `rupa` |
//! |---|---|---|---|
//! | `postgres` | [`DriverConfig::Postgres`] | [`PostgresOptions`] | `postgres` (async) |
//! | `postgres-sync` | [`DriverConfig::PostgresSync`] | [`PostgresOptions`] | `postgres-sync` |
//! | `sqlite` | [`DriverConfig::Sqlite`] | [`SqliteOptions`] | `sqlite` |
//! | `mysql` | [`DriverConfig::MySql`] | [`MySqlOptions`] | `mysql` |
//! | `sqlx-postgres` | [`DriverConfig::SqlxPostgres`] | [`PostgresOptions`] | `sqlx-postgres` |
//! | `sqlx-sqlite` | [`DriverConfig::SqlxSqlite`] | [`SqliteOptions`] | `sqlx-sqlite` |
//! | `sqlx-mysql` | [`DriverConfig::SqlxMySql`] | [`MySqlOptions`] | `sqlx-mysql` |
//! | `memory` | [`DriverConfig::Memory`] | none | `memory` |
//! | anything else | [`DriverConfig::Other`] | any keys, as strings | a third-party driver |
//!
//! Without a `driver` tag:
//!
//! - with no driver options, the config is [`DriverConfig::Auto`], and the
//!   registry picks the first registered driver for the URL scheme (the
//!   async Postgres driver before the sync one);
//! - with driver options, the variant is inferred from the URL scheme
//!   (`postgres:` → `postgres`, `sqlite:` → `sqlite`, `mysql:` →
//!   `sqlx-mysql`), so the options are still checked against the right type.
//!   Each is the preferred driver for its scheme, as in the facade's
//!   registry order (see `docs/benchmarks.md`, "Drivers").
//!
//! A tag names a database's options and its preferred driver, not a hard
//! requirement: if that driver isn't compiled in, the registry uses another
//! one for the same database and URL scheme (so `driver = "sqlite"` works in
//! a build with only `sqlx-sqlite`). Every driver for a database passes the
//! same conformance suite and stores values the same way.
//!
//! Unknown keys are an error for every known driver.
//!
//! # With aquifer
//!
//! The `aquifer` feature is unstable until aquifer itself is stable. It follows
//! aquifer's pre-releases, so any rupa release may move to an incompatible
//! aquifer version.
//!
//! With the `aquifer` feature, [`DbConfig`], [`PoolConfig`] and the driver
//! option structs are `aquifer::Config` types, so an application can nest them
//! in its own configuration, with a schema and defaults. `${KEY:default}`
//! placeholders suit the URL, the qualifier and `[pool]`, for example
//! `url = "${DATABASE_URL}"`. A placeholder or a variable of aquifer's
//! environment layer gives text, which a driver option takes only if it is
//! text or a duration: neither can set a boolean or a number such as
//! `foreign_keys` or `statement_cache_size`.
//!
//! The schema marks `url` as a secret.
//!
//! ```rust,ignore
//! use aquifer::ConfigManager;
//!
//! #[derive(serde::Deserialize, aquifer::Config)]
//! struct App {
//!     #[config(nested)]
//!     database: DbConfig,
//! }
//!
//! let manager = ConfigManager::builder().file("app.toml").load()?;
//! let app: App = manager.get_config("")?;
//! ```

#[cfg(feature = "aquifer")]
mod aquifer;
mod db;
mod driver;
mod duration;
mod journal_mode;
mod option_values;
mod options;
mod pool;
pub mod secret;
#[cfg(test)]
mod tests;

pub use db::DbConfig;
pub use driver::{DriverConfig, DriverOptionsError};
pub use duration::{DurationError, format_duration, parse_duration};
pub use journal_mode::JournalMode;
pub use options::{
    MySqlOptions, OpenMode, PostgresOptions, SqliteOptions, SqliteTarget, SqliteUrlError,
};
pub use pool::PoolConfig;
pub use secret::{redact_url, url_passwords};
