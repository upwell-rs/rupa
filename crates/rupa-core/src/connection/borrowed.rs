//! A connection behind `&dyn`, for repository trait objects: what
//! `repo.tx(&tx)` runs on when `repo` is an `Arc<dyn Trait>`. Its streamed
//! methods read through the connection's [`DynPortal`], when it has one.

use std::fmt;
use std::marker::PhantomData;

#[cfg(any(feature = "sync", feature = "async"))]
use super::Connection;
use super::DynPortal;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::DatabaseError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::ResultError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::graph::Script;
#[cfg(feature = "async")]
use crate::exec::{Awaited, BoxFuture};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::{ExecError, Outcome, Step, Write};
#[cfg(feature = "sync")]
use crate::exec::{Immediate, now};
use crate::ir::Statement;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::key::KeyError;
use crate::prepared::Bound;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::prepared::StaticQuery;
use crate::query::Expect;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::{Query, QueryResult};
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::row::RowCursor;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::value::ValueRef;

/// How a [`DynConnection`] of one mode returns a statement's outcome, and
/// a [`DynPortal`] a streamed result.
pub trait DynMode {
    /// What [`DynConnection::run_dyn`] returns.
    type Run<'a>;
    /// What [`DynConnection::run_script_dyn`] returns.
    #[doc(hidden)]
    type Script<'a>;
    /// The boxed cursor [`DynPortal::cursor_dyn`] returns: it fails with a
    /// [`DatabaseError`](crate::error::DatabaseError).
    type Cursor<'a>;
}

#[cfg(feature = "sync")]
impl DynMode for Immediate {
    type Run<'a> = Result<Outcome, DatabaseError>;
    type Script<'a> = Result<(), DatabaseError>;
    type Cursor<'a> = Box<dyn RowCursor<Error = DatabaseError> + 'a>;
}

#[cfg(feature = "async")]
impl DynMode for Awaited {
    type Run<'a> = BoxFuture<'a, Result<Outcome, DatabaseError>>;
    type Script<'a> = BoxFuture<'a, Result<(), DatabaseError>>;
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

    /// Runs a statement built once with the values of one call.
    fn run_bound_dyn<'a>(&'a self, bound: Bound<'a>, expect: Expect) -> M::Run<'a>;

    /// Runs the statements of `script`: in one transaction, a savepoint on a
    /// transaction, unless it is a single statement. Not public API.
    #[doc(hidden)]
    #[cfg(any(feature = "sync", feature = "async"))]
    fn run_script_dyn<'a>(&'a self, script: &'a mut (dyn Script + Send)) -> M::Script<'a>;

    /// The connection as a [`DynPortal`] of mode `M`, when it streams in
    /// that mode: what a repository trait object's streamed methods read.
    /// `None` for `Blocking` (and a `SingleConnection` over it), and for a
    /// sync connection serving an async repository.
    fn portal_dyn(&self) -> Option<&dyn DynPortal<M>>;
}

#[cfg(feature = "sync")]
impl<C: Connection<Mode = Immediate> + Sync + ?Sized> DynConnection<Immediate> for C {
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        now(self.run_statement(statement, expect)).map_err(ExecError::into_error)
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        now(self.run_bound(bound, expect)).map_err(ExecError::into_error)
    }

    fn run_script_dyn<'a>(
        &'a self,
        script: &'a mut (dyn Script + Send),
    ) -> Result<(), DatabaseError> {
        now(self.run_script(script)).map_err(ExecError::into_error)
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.sync_portal()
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
            self.run_statement(statement, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            self.run_bound(bound, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn run_script_dyn<'a>(
        &'a self,
        script: &'a mut (dyn Script + Send),
    ) -> BoxFuture<'a, Result<(), DatabaseError>> {
        Box::pin(async move { self.run_script(script).await.map_err(ExecError::into_error) })
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.async_portal()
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
/// time.
pub struct RepoOn<'a, R: ?Sized, M: DynMode, D = crate::dialect::DynDialect> {
    connection: &'a dyn DynConnection<M>,
    repository: PhantomData<fn() -> (*const R, D)>,
}

impl<'a, R: ?Sized, M: DynMode, D> RepoOn<'a, R, M, D> {
    /// The repository's queries on `connection`.
    pub fn new(connection: &'a dyn DynConnection<M>) -> Self {
        Self {
            connection,
            repository: PhantomData,
        }
    }

    /// The connection the queries run on.
    pub fn connection(&self) -> &'a dyn DynConnection<M> {
        self.connection
    }
}

impl<R: ?Sized, M: DynMode, D> Clone for RepoOn<'_, R, M, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: ?Sized, M: DynMode, D> Copy for RepoOn<'_, R, M, D> {}

impl<R: ?Sized, M: DynMode, D> fmt::Debug for RepoOn<'_, R, M, D> {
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

    let mut step = query.finish(outcome)?;

    loop {
        match step {
            Step::Done(result) => return Ok(result),
            Step::Then(pending) => {
                let outcome = connection.run_dyn(pending.statement(), pending.expect())?;

                step = pending.resume(outcome)?;
            }
        }
    }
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

    let mut step = query.finish(outcome)?;

    loop {
        match step {
            Step::Done(result) => return Ok(result),
            Step::Then(pending) => {
                let outcome = connection
                    .run_dyn(pending.statement(), pending.expect())
                    .await?;

                step = pending.resume(outcome)?;
            }
        }
    }
}

/// Runs the statement built once in `query` with `values` on a borrowed
/// sync connection: what a sync repository trait object's methods whose
/// statement doesn't depend on their values do.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn complete_static_dyn<R: QueryResult>(
    connection: &dyn DynConnection<Immediate>,
    query: &StaticQuery<R>,
    values: Result<&[ValueRef<'_>], KeyError>,
) -> Result<R, DatabaseError> {
    let built = query.query();

    built.ensure_runnable()?;

    let values = values.map_err(ResultError::Key)?;

    if built.loads().is_some() {
        return complete_dyn(
            connection,
            built.bind_slots(values).map_err(ResultError::from)?,
        );
    }

    let outcome = connection.run_bound_dyn(query.bind(values), built.expect())?;

    Ok(outcome.decode_for(built)?)
}

/// [`complete_static_dyn`] on a borrowed async connection.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn complete_static_dyn_awaited<R: QueryResult>(
    connection: &dyn DynConnection<Awaited>,
    query: &StaticQuery<R>,
    values: Result<&[ValueRef<'_>], KeyError>,
) -> Result<R, DatabaseError> {
    let built = query.query();

    built.ensure_runnable()?;

    let values = values.map_err(ResultError::Key)?;

    if built.loads().is_some() {
        let owned = built.bind_slots(values).map_err(ResultError::from)?;

        return complete_dyn_awaited(connection, owned).await;
    }

    let outcome = connection
        .run_bound_dyn(query.bind(values), built.expect())
        .await?;

    Ok(outcome.decode_for(built)?)
}

/// Runs `write` on a borrowed sync connection, all or nothing: what a sync
/// repository trait object's methods that write models with nested rows do.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn complete_write_dyn<R: Send, W>(
    connection: &dyn DynConnection<Immediate>,
    write: Write<R, W>,
) -> Result<R, DatabaseError> {
    let mut program = write.finished();

    connection.run_script_dyn(&mut program)?;

    Ok(program.into_result())
}

/// [`complete_write_dyn`] on a borrowed async connection.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn complete_write_dyn_awaited<R: Send, W>(
    connection: &dyn DynConnection<Awaited>,
    write: Write<R, W>,
) -> Result<R, DatabaseError> {
    let mut program = write.finished();

    connection.run_script_dyn(&mut program).await?;

    Ok(program.into_result())
}
