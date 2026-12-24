//! Postgres on [`sqlx::Postgres`] (feature `postgres`).
//!
//! Values are bound with their own Postgres types (`bigint` for `i64`,
//! `jsonb` for JSON, `timestamptz` for `DateTime<Utc>`); Postgres casts them
//! to the column's type where an implicit or assignment cast exists, e.g. an
//! `i64` into an `integer` column. Integer columns are read at any width,
//! narrowed when the value fits.
//!
//! The registry driver is `sqlx-postgres`, for `postgres:` and
//! `postgresql:` URLs, with [`PostgresOptions`](rupa_core::config::PostgresOptions). TLS is configured in the URL
//! (`?sslmode=require`) and needs a `tls-*` feature.

mod array;
mod backend;
mod composite;
mod custom;
mod oid;
#[cfg(feature = "pool")]
mod pool;
mod set;

use crate::{SqlxExecutor, SqlxTx};

pub use composite::{ConvertError, FieldReadError, WriteError};
pub use set::MalformedBits;

#[cfg(feature = "dynamic")]
pub use pool::PgDriver;
#[cfg(feature = "pool")]
pub use pool::{PgManager, PgPool};
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};

/// An executor on one `PgConnection`.
pub type PgExecutor = SqlxExecutor<sqlx::Postgres>;
/// A transaction on a [`PgExecutor`].
pub type PgTx<'t> = SqlxTx<'t, sqlx::Postgres>;
