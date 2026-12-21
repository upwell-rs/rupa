//! [`Backend`]: the glue between rupa and sqlx for one database.

use std::future::Future;
use std::sync::Arc;

use futures_util::Stream;
use futures_util::lock::MutexGuard;
use rupa_core::{Dialect, RowError, SqlType, Value};
use rupa_sql::Keep;

use crate::SqlxError;
use crate::composites::{Composites, Connection};
#[cfg(feature = "migrations")]
use crate::migrations;

pub(crate) type BoxDynError = Box<dyn std::error::Error + Send + Sync>;

pub(crate) mod sealed {
    /// Keeps [`Backend`](super::Backend) to the databases of this crate.
    pub trait Sealed {}
}

/// A sqlx database rupa can drive: [`sqlx::Postgres`], [`sqlx::MySql`] or
/// [`sqlx::Sqlite`], each behind its cargo feature.
///
/// The glue between rupa and sqlx for one database: its dialect, how
/// [`Value`]s are bound and read, and the few calls whose types differ per
/// database. Sealed; the methods are implementation details.
pub trait Backend: sqlx::Database + sqlx::database::HasStatementCache + sealed::Sealed {
    /// The rupa dialect statements are rendered in.
    type Dialect: Dialect + Copy + Default + Send + Sync + 'static;

    /// The engine's migration session state.
    #[cfg(feature = "migrations")]
    #[doc(hidden)]
    type Migration: migrations::Engine<Self>;

    /// The registry name of this database's [`SqlxDriver`](crate::SqlxDriver).
    const DRIVER: &'static str;

    /// URL schemes this database's [`SqlxDriver`](crate::SqlxDriver) accepts.
    const SCHEMES: &'static [&'static str];

    /// Appends `value` to `args`. A composite value is written with the
    /// fields `composites` has for its type.
    #[doc(hidden)]
    fn bind(
        args: &mut Self::Arguments,
        value: &Value,
        composites: &Composites,
    ) -> Result<(), BoxDynError>;

    /// Checks the composite types of `values` against `conn`'s database,
    /// each once per connection, and records their fields in `composites`.
    /// A Rust type with other fields than the database's is
    /// [`SqlxError::Fields`]. Only PostgreSQL has composite types.
    #[doc(hidden)]
    fn resolve<'c>(
        conn: &'c mut Self::Connection,
        composites: &'c mut Composites,
        values: &'c [Value],
    ) -> impl Future<Output = Result<(), SqlxError>> + Send + 'c {
        let _ = (conn, composites, values);

        std::future::ready(Ok(()))
    }

    /// Reads column `index` of `row` (in range) as `want`.
    #[doc(hidden)]
    fn read(row: &Self::Row, index: usize, want: SqlType) -> Result<Value, RowError>;

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`; returns the affected-row count.
    #[doc(hidden)]
    fn execute<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
    ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c;

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`, and collects up to `limit` rows.
    #[doc(hidden)]
    fn fetch<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
        limit: Option<usize>,
    ) -> impl Future<Output = Result<Vec<Self::Row>, sqlx::Error>> + Send + 'c;

    /// The rows of a prepared, cached statement, read as they are polled.
    /// The stream owns the locked connection it reads from (see
    /// `sqlx_lazy!`).
    #[doc(hidden)]
    type Lazy<'c>: Stream<Item = Result<Self::Row, sqlx::Error>> + Send + Unpin + 'c;

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`, on the locked `conn`, whose rows are read as the
    /// stream is polled.
    #[doc(hidden)]
    fn lazy(
        conn: MutexGuard<'_, Connection<Self>>,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
    ) -> Self::Lazy<'_>;

    /// Runs a statement prepared for this run only and collects its rows:
    /// the `DECLARE` and `FETCH` of a server-side cursor, whose texts name
    /// one cursor each and would only churn the statement cache.
    #[doc(hidden)]
    fn fetch_once<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
    ) -> impl Future<Output = Result<Vec<Self::Row>, sqlx::Error>> + Send + 'c;

    /// Runs `;`-separated SQL without parameters or preparing (transaction
    /// control, DDL). A script that must be split is split whole first.
    #[doc(hidden)]
    fn script<'c>(
        conn: &'c mut Self::Connection,
        sql: &'c str,
    ) -> impl Future<Output = Result<(), SqlxError>> + Send + 'c;

    /// Sends `sql` as one simple query, unsplit.
    #[cfg(feature = "migrations")]
    #[doc(hidden)]
    fn raw<'c>(
        conn: &'c mut Self::Connection,
        sql: &'c str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send + 'c;
}

/// Implements [`Backend`]'s I/O methods for one database; they are the same
/// code, but sqlx's executor bounds are only nameable per database.
macro_rules! sqlx_io {
    ($db:ty) => {
        /// rupa SQL is generated with every value bound, never spliced.
        fn execute<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            keep: rupa_sql::Keep,
        ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c {
            async move {
                let result = sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .persistent(keep.is_cached())
                    .execute(&mut *conn)
                    .await?;
                Ok(result.rows_affected())
            }
        }

        #[cfg(feature = "migrations")]
        fn raw<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: &'c str,
        ) -> impl Future<Output = Result<(), sqlx::Error>> + Send + 'c {
            async move {
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                    .execute(&mut *conn)
                    .await
                    .map(drop)
            }
        }

        type Lazy<'c> = lazy::Streaming<'c>;

        fn lazy(
            conn: futures_util::lock::MutexGuard<'_, crate::composites::Connection<$db>>,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            keep: rupa_sql::Keep,
        ) -> lazy::Streaming<'_> {
            lazy::Streaming::new(self_cell::MutBorrow::new(conn), |conn| {
                sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .persistent(keep.is_cached())
                    .fetch(&mut conn.borrow_mut().raw)
            })
        }

        fn fetch_once<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
        ) -> impl Future<Output = Result<Vec<<$db as sqlx::Database>::Row>, sqlx::Error>> + Send + 'c
        {
            sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                .persistent(false)
                .fetch_all(&mut *conn)
        }

        /// Dropping the stream discards the remaining rows.
        fn fetch<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            keep: rupa_sql::Keep,
            limit: Option<usize>,
        ) -> impl Future<Output = Result<Vec<<$db as sqlx::Database>::Row>, sqlx::Error>> + Send + 'c
        {
            use futures_util::{StreamExt as _, TryStreamExt as _};
            async move {
                let query = sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .persistent(keep.is_cached());
                match limit {
                    None => query.fetch_all(&mut *conn).await,
                    Some(limit) => query.fetch(&mut *conn).take(limit).try_collect().await,
                }
            }
        }
    };
}
pub(crate) use sqlx_io;

/// Defines `lazy::Streaming`, [`Backend::Lazy`] for one database: the
/// locked connection together with sqlx's row stream that borrows it, in
/// one `self_cell` (sqlx's stream borrows `&mut` the connection, and a
/// streamed result outlives the call that locked it). Dropping it drops
/// sqlx's stream, then the guard. `self_cell` takes no type parameters, so
/// it is defined per database.
macro_rules! sqlx_lazy {
    ($db:ty, $row:ty) => {
        mod lazy {
            use std::pin::Pin;
            use std::task::{Context, Poll};

            use futures_util::lock::MutexGuard;
            use futures_util::stream::{BoxStream, Stream};
            use self_cell::{MutBorrow, self_cell};

            type Fetching<'a> = BoxStream<'a, Result<$row, sqlx::Error>>;

            self_cell!(
                /// A statement's rows, read from the locked connection as
                /// they are polled.
                pub struct Streaming<'c> {
                    owner: MutBorrow<MutexGuard<'c, crate::composites::Connection<$db>>>,

                    #[covariant]
                    dependent: Fetching,
                }
            );

            impl Stream for Streaming<'_> {
                type Item = Result<$row, sqlx::Error>;

                fn poll_next(
                    self: Pin<&mut Self>,
                    cx: &mut Context<'_>,
                ) -> Poll<Option<Self::Item>> {
                    self.get_mut()
                        .with_dependent_mut(|_, rows| rows.as_mut().poll_next(cx))
                }
            }
        }
    };
}
pub(crate) use sqlx_lazy;
