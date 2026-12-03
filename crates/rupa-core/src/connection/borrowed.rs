//! A connection behind `&dyn`, for repository trait objects: what
//! `repo.tx(&tx)` runs on when `repo` is an `Arc<dyn Trait>`. A repository
//! trait with streamed methods borrows a [`DynPortal`](super::DynPortal)
//! instead.

use std::fmt;
use std::marker::PhantomData;

#[cfg(any(feature = "sync", feature = "async"))]
use super::Connection;
use super::DynPortal;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::DatabaseError;
#[cfg(feature = "async")]
use crate::exec::{Awaited, BoxFuture};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::{ExecError, Outcome};
#[cfg(feature = "sync")]
use crate::exec::{Immediate, now};
use crate::ir::Statement;
use crate::query::Expect;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::{Query, QueryResult};
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::row::RowCursor;

/// How a [`DynConnection`] of one mode returns a statement's outcome, and
/// a [`DynPortal`](super::DynPortal) a streamed result.
pub trait DynMode {
    /// What [`DynConnection::run_dyn`] returns.
    type Run<'a>;
    /// The boxed cursor [`DynPortal::cursor_dyn`](super::DynPortal::cursor_dyn)
    /// returns: it fails with a [`DatabaseError`].
    type Cursor<'a>;
}

#[cfg(feature = "sync")]
impl DynMode for Immediate {
    type Run<'a> = Result<Outcome, DatabaseError>;
    type Cursor<'a> = Box<dyn RowCursor<Error = DatabaseError> + 'a>;
}

#[cfg(feature = "async")]
impl DynMode for Awaited {
    type Run<'a> = BoxFuture<'a, Result<Outcome, DatabaseError>>;
    type Cursor<'a> = Box<dyn AsyncRowCursor<Error = DatabaseError> + 'a>;
}

/// A [`Connection`] borrowed as a trait object, in mode `M`: every
/// connection is one for the modes it can serve. A sync connection's
/// statements return directly; nothing is allocated. An async one returns a
/// boxed future, the one allocation a trait object's future needs. Sync
/// connections serve async repositories too.
pub trait DynConnection<M: DynMode>: Sync {
    /// Runs one statement.
    fn run_dyn<'a>(&'a self, statement: &'a Statement, expect: Expect) -> M::Run<'a>;
}

#[cfg(feature = "sync")]
impl<C: Connection<Mode = Immediate> + Sync + ?Sized> DynConnection<Immediate> for C {
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        now(self.run(statement, expect)).map_err(ExecError::into_error)
    }
}

#[cfg(feature = "async")]
impl<C: Connection + Sync + ?Sized> DynConnection<Awaited> for C {
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            self.run(statement, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }
}

/// A borrowed connection trait object a [`RepoOn`] runs on:
/// `dyn DynConnection<M>`, or `dyn DynPortal<M>` for a repository trait
/// with streamed methods.
pub trait Borrowed<M: DynMode> {
    /// The connection, for the statements that are not streamed.
    fn as_connection(&self) -> &dyn DynConnection<M>;
}

impl<M: DynMode> Borrowed<M> for dyn DynConnection<M> + '_ {
    fn as_connection(&self) -> &dyn DynConnection<M> {
        self
    }
}

impl<M: DynMode> Borrowed<M> for dyn DynPortal<M> + '_ {
    fn as_connection(&self) -> &dyn DynConnection<M> {
        self
    }
}

/// A repository trait object's queries on a borrowed connection: what
/// `repo.tx(&tx)` returns when `repo` is an `Arc<dyn Trait>`. It holds only
/// the reference; `#[repository]` implements the trait for it, so the
/// trait's methods run on the connection.
///
/// `R` is the repository trait object, `M` the repository's mode
/// (`Immediate` or `Awaited`) and `D` the dialect statically gated query
/// functions are checked against: the connection's is only known at run
/// time. `K` is the borrowed trait object: `dyn DynConnection<M>`, or, for
/// a repository trait with streamed methods, `dyn DynPortal<M>`, which only
/// a transaction or a checked-out connection is.
pub struct RepoOn<
    'a,
    R: ?Sized,
    M: DynMode,
    D = crate::dialect::DynDialect,
    K: ?Sized + 'a = dyn DynConnection<M> + 'a,
> {
    connection: &'a K,
    repository: Types<R, D, M>,
}

/// What [`RepoOn`] holds of the types it is generic over and doesn't
/// store: the repository trait object, the dialect and the mode.
type Types<R, D, M> = PhantomData<fn() -> (*const R, D, M)>;

impl<'a, R: ?Sized, M: DynMode, D, K: ?Sized + Borrowed<M>> RepoOn<'a, R, M, D, K> {
    /// The repository's queries on `connection`.
    pub fn new(connection: &'a K) -> Self {
        Self {
            connection,
            repository: PhantomData,
        }
    }

    /// The connection the queries run on.
    pub fn connection(&self) -> &'a dyn DynConnection<M> {
        self.connection.as_connection()
    }
}

impl<'a, R: ?Sized, M: DynMode, D> RepoOn<'a, R, M, D, dyn DynPortal<M> + 'a> {
    /// The transaction or checked-out connection the queries, streamed
    /// ones included, run on.
    pub fn portal(&self) -> &'a dyn DynPortal<M> {
        self.connection
    }
}

impl<R: ?Sized, M: DynMode, D, K: ?Sized> Clone for RepoOn<'_, R, M, D, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: ?Sized, M: DynMode, D, K: ?Sized> Copy for RepoOn<'_, R, M, D, K> {}

impl<R: ?Sized, M: DynMode, D, K: ?Sized> fmt::Debug for RepoOn<'_, R, M, D, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RepoOn").finish_non_exhaustive()
    }
}

/// Runs `query` on a borrowed sync connection. What generated repository
/// trait objects do; not public API.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn complete_dyn<R: QueryResult>(
    connection: &dyn DynConnection<Immediate>,
    query: Query<R>,
) -> Result<R, DatabaseError> {
    query.ensure_runnable()?;

    let outcome = connection.run_dyn(query.statement(), query.expect())?;

    Ok(outcome.decode()?)
}

/// Runs `query` on a borrowed connection, awaited. What generated repository
/// trait objects do; not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn complete_dyn_awaited<R: QueryResult>(
    connection: &dyn DynConnection<Awaited>,
    query: Query<R>,
) -> Result<R, DatabaseError> {
    query.ensure_runnable()?;

    let outcome = connection
        .run_dyn(query.statement(), query.expect())
        .await?;

    Ok(outcome.decode()?)
}
