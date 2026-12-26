//! RUPA — Rust Unified Persistence API.
//!
//! Facade crate: re-exports the standalone API. Everything beyond the
//! statically typed, sans-IO core is opt-in through cargo features, and
//! nothing is compiled that wasn't asked for:
//!
//! | feature | adds |
//! |---|---|
//! | `chrono`, `uuid` (default) | date, time and UUID columns, in every enabled driver |
//! | `decimal` | exact `Decimal<P, S>` columns, in every enabled driver |
//! | `sync` | [`sync`]: blocking executors, transactions and pools; plain-`fn` repositories |
//! | `async` | [`asynchronous`]: async executors, transactions and pools; `async fn` repositories |
//! | `dynamic` | run-time driver selection and type erasure ([`registry()`], [`connect`], `Database`) |
//! | `postgres`, `postgres-sync`, `sqlite`, `sqlite-unbundled`, `mysql`, `memory`, `sqlx-*` | drivers |
//! | `tls-rustls` | TLS for every enabled networked driver |
//! | `migrations` | explicit SQL/Rust migration catalogs and native SQLite apply |
//! | `tracing` | spans and events for statements, transactions, connections, pool timeouts and migrations, with failures and slow statements as warnings; not part of `full` |
//! | `log` | the same events as `log` records, for applications that use the `log` crate; not part of `full` |
//! | `metrics` | counts and times of the same work and of every pool checkout, through the `metrics` crate, beside `tracing` or `log` or alone; not part of `full` |
//! | `full` | every driver, plus `dynamic` and `migrations` |
//!
//! What `tracing`, `log` and `metrics` report isn't a stable interface yet:
//! targets, span names, field names, record texts, and the names and labels of
//! metrics may still change until 1.0.
//!
//! With both `tracing` and `log`, nothing is written twice: rupa emits `tracing`
//! events, which reach `log` only while no `tracing` subscriber has been set.
//! `metrics` works beside both. rupa installs no recorder: the application does.
//!
//! # Execution modes
//!
//! Execution comes in two modes with the same names: [`sync`] (feature
//! `sync`) and [`asynchronous`] (feature `async`). Each has its
//! `Executor`, `Transaction`, `Transactional`, `TxConnection`, `Tx`, `Pool`,
//! `OwnedTx`, `Connect` and `SecureTransactional`; neither mode is on by
//! default, and each driver feature enables the one it needs. [`prelude`]
//! brings every enabled mode's method traits into scope anonymously, so
//! method calls work in either mode; bounds and types name the traits
//! through their mode (`E: rupa::sync::Transactional`, or
//! `use rupa::asynchronous::*;`). The root holds only what both modes share,
//! such as the mode-generic [`Connection`] repositories run on.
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
/// The name `__rupa` that the code `include_schema!` includes calls this
/// crate by. The macro imports it with a glob, which two expansions in one
/// module may repeat, where a named import would clash. Not public API.
#[doc(hidden)]
pub mod __schema_alias {
    pub use crate as __rupa;
}
#[cfg(feature = "dynamic")]
mod registry;
mod verify;

/// Builds and renders every statement the named `#[repository]` traits
/// build once, for every SQL dialect, failing the test with each one that
/// can't run and why: what its first call would fail with.
///
/// A repository method whose statement doesn't depend on its values (each
/// argument stands where a value goes) keeps it in a `static`, built on its
/// first call and rendered once per dialect; `verify!` makes that happen in
/// a test instead. Name the dialects to check when the repository uses
/// functions only some dialects have.
///
/// ```
/// # #[cfg(feature = "sync")] {
/// use rupa::{Entity, repository, verify};
///
/// #[derive(Entity, Debug)]
/// #[entity(table = "users", get)]
/// struct User {
///     #[id]
///     id: i64,
///     email: String,
/// }
///
/// #[repository]
/// trait Users {
///     #[query(get)]
///     fn by_id(&self, id: i64) -> Result<Option<User>, rupa::DatabaseError>;
///
///     #[query(filter = email == $email)]
///     fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;
/// }
///
/// verify!(Users);
/// verify!(Users; dialects = [rupa::Postgres, rupa::Sqlite]);
/// # }
/// ```
#[macro_export]
macro_rules! verify {
    ($($repository:path),+ $(,)?) => {
        $(
            $crate::__macro_support::verify(
                ::core::stringify!($repository),
                &<dyn $repository>::__rupa_statics(),
                &$crate::__macro_support::SQL_DIALECTS,
            );
        )+
    };
    ($($repository:path),+ ; dialects = [$($dialect:expr),+ $(,)?]) => {{
        let dialects: &[&dyn $crate::Dialect] = &[$(&$dialect),+];

        $(
            $crate::__macro_support::verify(
                ::core::stringify!($repository),
                &<dyn $repository>::__rupa_statics(),
                dialects,
            );
        )+
    }};
}

/// Includes the types `rupa-build` generated for a schema in the build
/// script, from the migrations (`Migrations::schema`,
/// `Migrations::from_catalog`) or from a migrated database
/// (`Migrations::from_database`): one
/// `#[derive(Entity)]` struct per table, or a `table!` marker for a table
/// without a primary key of one to four columns.
///
/// It reads `OUT_DIR/rupa-schema/<stream>.rs`, so it is used in the crate
/// whose build script generated it, inside the module that should hold the
/// types. Rust-analyzer sees them like any other code. The generated code
/// names `rupa` through this macro, so the application needs no `chrono`,
/// `uuid`, `bytes` or `serde_json` of its own; a `Decimal<P, S>` column
/// needs rupa's `decimal` feature.
///
/// Several streams can be included in one module, as long as their types'
/// names differ.
///
/// ```ignore
/// pub mod schema {
///     rupa::include_schema!("primary");
///     rupa::include_schema!("analytics");
/// }
/// ```
#[macro_export]
macro_rules! include_schema {
    ($stream:literal) => {
        #[allow(unused_imports)]
        use $crate::__schema_alias::*;

        ::std::include!(::std::concat!(
            ::std::env!("OUT_DIR"),
            "/rupa-schema/",
            $stream,
            ".rs"
        ));
    };
}

pub use rupa_core as core;
pub use rupa_dsl_std as dsl_std;
pub use rupa_macros as macros;
#[cfg(feature = "migrations")]
pub use rupa_migrate as migrate;
pub use rupa_sql as sql;

#[cfg(feature = "dynamic")]
pub use registry::{connect, registry};
/// Typed aggregates (`count`, `sum`, `avg`, `min`, `max`) and their result
/// types.
pub use rupa_core::aggregate;
pub use rupa_core::aggregate::{avg, count, count_all, count_distinct, max, min, sum};
pub use rupa_core::config::{
    DbConfig, DriverConfig, JournalMode, MySqlOptions, PoolConfig, PostgresOptions, SqliteOptions,
};
#[cfg(feature = "async")]
pub use rupa_core::connection::PortalConnection;
pub use rupa_core::connection::{DynPortal, OpenTransaction};
/// Exact decimals (feature `decimal`): [`Decimal<P, S>`](rupa_core::Decimal).
#[cfg(feature = "decimal")]
pub use rupa_core::decimal;
pub use rupa_core::dialect::{
    Capability, Dialect, DialectId, DynDialect, Memory, MySql, Postgres, Sqlite, Supports,
};
pub use rupa_core::error;
pub use rupa_core::error::{
    Clause, ConflictError, ConflictKind, ConnectError, ConnectionKind, ConstraintKind,
    DatabaseError, DecodeError, DecodeReason, DslError, ErrorKind, ResultError, RowError,
    RowSource, SourceError, TimeoutKind, TxError, WriteError,
};
pub use rupa_core::exec::{ExecError, Outcome, Pending, Step};
pub use rupa_core::fetch::{self, Batch};
pub use rupa_core::lock;
pub use rupa_core::pool::PoolStatus;
#[cfg(feature = "dynamic")]
pub use rupa_core::registry::{Database, Driver, Registry};
pub use rupa_core::repo::RepoIter;
#[cfg(feature = "async")]
pub use rupa_core::repo::{RepoFuture, RepoStream};
pub use rupa_core::security::{SecureTx, SecurityContext};
pub use rupa_core::subquery;
pub use rupa_core::subquery::{exists, not_exists, scalar};
pub use rupa_core::tx::{IsolationLevel, TxAccess, TxOptions};
pub use rupa_core::{
    Arity, BytesTooLong, CanDelete, CanGet, CanInsert, CanUpdateColumns, CastTarget, Column,
    Composite, Connection, Cursor, CursorError, CursorPage, DynRepository, Dynamic, Entity,
    EnumValue, Execute, Expr, ExprOps, FieldMismatch, Filter, FromRow, IdArg, InsertOf,
    InsertValue, Insertable, IntoInsertable, IntoUpdatable, JoinFilter, Json, JsonKind, KeyError,
    KeyReference, Keyed, LoadError, Many, Model, ModelAggregate, ModelColumn, ModelSelect, NoKey,
    One, Order, Page, Paged, PagedError, Query, Reference, Relation, Scalar, SqlType, Text,
    TooLong, UniqueKey, UnknownLabel, Updatable, UpdateOf, UpdateValue, Upserted, Value, VarBinary,
    VarChar, Write, bind, delete, excluded, get, insert, json, raw, select, update,
};
#[cfg(feature = "decimal")]
pub use rupa_core::{Decimal, DecimalError};
/// A migration written as steps (feature `migrations`), which `rupa-build`
/// reads too: one call is one file.
#[cfg(feature = "migrations")]
pub use rupa_macros::schema_change;
pub use rupa_macros::{
    Composite, Entity, EnumValue, Filter, Insertable, Model, Updatable, on, query, repository,
    table,
};

/// Blocking execution (feature `sync`): executors, transactions, pools and
/// advisory locks whose methods return their result directly.
///
/// `rupa::asynchronous` has the same names. [`prelude`] brings the method
/// traits into scope; code that names them in bounds or types imports them
/// from here (`use rupa::sync::*;`).
#[cfg(feature = "sync")]
pub mod sync {
    pub use rupa_core::sync::*;
}

/// Async execution (feature `async`): executors, transactions, pools and
/// advisory locks whose methods return futures, plus `Blocking` (with
/// `sync`) to drive a sync executor from async code.
///
/// `rupa::sync` has the same names. [`prelude`] brings the method traits
/// into scope; code that names them in bounds or types imports them from
/// here (`use rupa::asynchronous::*;`).
#[cfg(feature = "async")]
pub mod asynchronous {
    pub use rupa_core::asynchronous::*;
}

/// DSL functions: the built-ins, and the macro to write your own. The body
/// works on plain `Expr<T>`; a call takes the scope of its arguments, so
/// `starts_with_ci(User::EMAIL, "a")` is an `Expr<bool, User>` that only a
/// statement on `User` accepts.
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
///
/// It also brings each enabled mode's `Executor`, `Transaction`,
/// `Transactional` and `SecureTransactional`, and `Execute`, into scope
/// anonymously, so `.begin()`, `.execute(..)` (streamed queries too) and
/// `.commit()` work on sync and async executors alike, whichever modes the
/// build turns on. The names stay
/// out of scope: bounds and types name them through `rupa::sync` or
/// `rupa::asynchronous` (`E: rupa::sync::Transactional`).
pub mod prelude {
    #[cfg(feature = "async")]
    pub use crate::asynchronous::{
        Executor as _, SecureTransactional as _, Transaction as _, Transactional as _,
    };
    #[cfg(feature = "sync")]
    pub use crate::sync::{
        Executor as _, SecureTransactional as _, Transaction as _, Transactional as _,
    };
    pub use rupa_core::error::DatabaseError;
    pub use rupa_core::prelude::*;
    pub use rupa_core::tx::TxOptions;
    pub use rupa_core::{Connection, DbConfig};
    pub use rupa_macros::{
        Composite, Entity, EnumValue, Filter, Insertable, Model, Updatable, on, query, repository,
    };
    #[cfg(feature = "migrations")]
    #[allow(
        unused_imports,
        reason = "empty unless exactly one migration mode is enabled"
    )]
    pub use rupa_migrate::prelude::*;
}
