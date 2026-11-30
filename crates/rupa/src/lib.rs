//! RUPA — Rust Unified Persistence API.
//!
//! Facade crate: re-exports the standalone API. Everything beyond the sync,
//! statically typed core is opt-in through cargo features, and nothing is
//! compiled that wasn't asked for:
//!
//! | feature | adds |
//! |---|---|
//! | `chrono`, `uuid` (default) | date, time and UUID columns, in every enabled driver |
//! | `decimal` | exact `Decimal<P, S>` columns, in every enabled driver |
//! | `async` | async executors, transactions, pools and repositories |
//! | `tokio` | sync methods of async repositories block with `block_in_place` |
//! | `dynamic` | run-time driver selection and type erasure ([`registry()`], [`connect`], `Database`) |
//! | `postgres`, `postgres-sync`, `sqlite`, `sqlite-unbundled`, `mysql`, `memory`, `sqlx-*` | drivers |
//! | `tls-rustls` | TLS for every enabled networked driver |
//! | `migrations` | explicit SQL/Rust migration catalogs and native SQLite apply |
//! | `full` | every driver, plus `dynamic` and `migrations` |
//!
//! # Statically typed (the default)
//!
//! Use the driver's pool or executor directly: no erasure, no dynamic
//! dispatch per statement.
//!
//! ```ignore
//! let pool = rupa::drivers::sqlite::SqlitePool::connect(&DbConfig::new("sqlite://app.db"))?;
//! let users = UserRepositoryRepo::new(&pool);
//! ```
//!
//! Every pool, connection and transaction is a [`Connection`], and so is a
//! `&`, `&mut`, `Box`, `Rc` or `Arc` of one. A repository holds one, and
//! branches into a transaction itself:
//!
//! ```ignore
//! let notes = NoteRepositoryRepo::new(&pool);
//! let tx = notes.open_tx(None)?;
//! tx.add(&note)?;
//! tags.tx(tx.connection()).add(&tag)?;   // another repository, same transaction
//! tx.commit()?;
//! ```
//!
//! # Chosen at run time (`dynamic`)
//!
//! ```ignore
//! let db: rupa::Database = rupa::connect(&DbConfig::new("sqlite://app.db")).await?;
//! let users = UserRepositoryRepo::new(&db);
//! ```
//!
//! [`registry()`] lists the drivers compiled in, in the order they are
//! tried for a URL scheme. See `rupa_core::registry` for the details and
//! [`rupa_core::config`] for the configuration format.
//!
//! # Errors
//!
//! Repositories and erased executors fail with [`DatabaseError`], which
//! keeps the driver's error and classifies it: [`DatabaseError::kind`] is an
//! [`ErrorKind`] tree (`Constraint(ConstraintKind::Unique)`,
//! `Conflict(ConflictKind::Deadlock)`, `Timeout(TimeoutKind::Statement)`,
//! ..) mapped the same way on every backend. Each group ends in `Any` for a
//! cause the backend did not report, so match a group as a whole unless you
//! need the exact cause. [`DatabaseError::is_not_found`] says a `T` query
//! matched no row, [`DatabaseError::is_retryable`] that the transaction lost
//! to a concurrent one, and [`DatabaseError::constraint`] names the broken
//! constraint where the database reports it. A
//! repository method may return any `E: From<DatabaseError>` instead, such
//! as an application error with a `#[from] rupa::DatabaseError` variant (see
//! the `memory_repository_test` example).

#![warn(missing_docs)]

#[doc(hidden)]
pub mod __macro_support;
#[cfg(feature = "dynamic")]
mod registry;

pub use rupa_core as core;
pub use rupa_dsl_std as dsl_std;
pub use rupa_macros as macros;
#[cfg(feature = "migrations")]
pub use rupa_migrate as migrate;
pub use rupa_sql as sql;

#[cfg(feature = "dynamic")]
pub use registry::{connect, registry};
pub use rupa_core::config::{
    DbConfig, DriverConfig, MySqlOptions, PoolConfig, PostgresOptions, SqliteOptions,
};
/// Exact decimals (feature `decimal`): [`Decimal<P, S>`](rupa_core::Decimal).
#[cfg(feature = "decimal")]
pub use rupa_core::decimal;
pub use rupa_core::dialect::{
    Capability, Dialect, DialectId, DynDialect, Memory, MySql, Postgres, Sqlite, Supports,
};
#[cfg(feature = "dynamic")]
pub use rupa_core::erased::{BoxAsyncExecutor, BoxAsyncTx, BoxExecutor, BoxTx};
pub use rupa_core::error;
pub use rupa_core::error::{
    ConflictError, ConflictKind, ConnectError, ConnectionKind, ConstraintKind, DatabaseError,
    DecodeError, DslError, ErrorKind, ResultError, RowError, TimeoutKind, TxError,
};
#[cfg(feature = "async")]
pub use rupa_core::exec::{AsyncExecutor, Awaited, Blocking};
pub use rupa_core::exec::{ExecError, Executor, Immediate, now};
pub use rupa_core::lock;
#[cfg(feature = "async")]
pub use rupa_core::pool::{AsyncConnect, AsyncPool, OwnedAsyncTx, SingleConnection};
pub use rupa_core::pool::{Connect, OwnedTx, Pool, PoolStatus, SyncConnect};
#[cfg(feature = "dynamic")]
pub use rupa_core::registry::{Database, Driver, Registry};
#[cfg(feature = "async")]
pub use rupa_core::security::AsyncSecureTransactional;
pub use rupa_core::security::{SecureTransactional, SecureTx, SecurityContext};
#[cfg(feature = "async")]
pub use rupa_core::tx::{AsyncTransaction, AsyncTransactional, AsyncTx, AsyncTxConnection};
pub use rupa_core::tx::{
    IsolationLevel, Transaction, Transactional, Tx, TxAccess, TxConnection, TxOptions,
};
pub use rupa_core::{
    BytesTooLong, CastTarget, Column, Connection, Deletable, DynRepository, Dynamic, Entity, Expr,
    ExprOps, FromRow, Gettable, IdArg, Insertable, Json, JsonKind, KeyError, KeyReference, Keyed,
    NoKey, Query, Reference, Relation, Scalar, SqlType, Text, TooLong, UniqueKey, Updatable,
    Upserted, Value, VarBinary, VarChar, bind, delete, excluded, get, insert, json, raw, select,
    update,
};
#[cfg(feature = "decimal")]
pub use rupa_core::{Decimal, DecimalError};
pub use rupa_macros::{
    Deletable, Entity, Gettable, Insertable, Joined, Updatable, on, query, repository, table,
};

/// DSL functions: the built-ins, and the macro to write your own.
///
/// ```ignore
/// use rupa::dsl::{self, Dialect, DialectId, DslError, Expr};
///
/// #[dsl::function(requires = Ilike)]          // or runtime-checked: branch on `dialect.id()`
/// fn starts_with_ci(dialect: &dyn Dialect, s: Expr<String>, prefix: Expr<String>) -> Result<Expr<bool>, DslError> { .. }
/// ```
pub mod dsl {
    pub use rupa_core::dialect::{Capability, Dialect, DialectId, DslAvailable, Supports, caps};
    pub use rupa_core::{DslError, Expr, Text, Value, json};
    pub use rupa_dsl_std::*;
    pub use rupa_macros::function;
}

/// The driver crates enabled by cargo features.
pub mod drivers {
    #[cfg(feature = "memory")]
    pub use rupa_driver_memory as memory;
    #[cfg(feature = "mysql")]
    pub use rupa_driver_mysql as mysql;
    #[cfg(feature = "postgres-sync")]
    pub use rupa_driver_postgres as postgres_sync;
    #[cfg(feature = "sqlite-unbundled")]
    pub use rupa_driver_rusqlite as sqlite;
    #[cfg(any(
        feature = "sqlx-postgres",
        feature = "sqlx-mysql",
        feature = "sqlx-sqlite",
        feature = "sqlx-sqlite-unbundled"
    ))]
    pub use rupa_driver_sqlx as sqlx;
    #[cfg(feature = "postgres")]
    pub use rupa_driver_tokio_postgres as postgres;
}

/// The names most code needs: `use rupa::prelude::*`.
pub mod prelude {
    pub use rupa_core::error::DatabaseError;
    pub use rupa_core::prelude::*;
    #[cfg(feature = "async")]
    pub use rupa_core::tx::{AsyncTransaction, AsyncTransactional};
    pub use rupa_core::tx::{Transaction, Transactional, TxOptions};
    pub use rupa_core::{Connection, DbConfig};
    pub use rupa_macros::{
        Deletable, Entity, Gettable, Insertable, Joined, Updatable, on, query, repository,
    };
    #[cfg(feature = "migrations")]
    #[allow(
        unused_imports,
        reason = "empty unless exactly one migration mode is enabled"
    )]
    pub use rupa_migrate::prelude::*;
}
