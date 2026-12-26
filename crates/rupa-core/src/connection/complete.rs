//! The free functions that run a built query on a connection and decode its
//! result: what repository methods call.

use std::future::Future;

use crate::error::ResultError;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::Write;
use crate::key::KeyError;
use crate::prepared::StaticQuery;
#[cfg(feature = "sync")]
use crate::query::Query;
use crate::query::QueryResult;
use crate::value::ValueRef;

use super::Connection;

/// Runs `query` on a blocking `connection` and decodes its result, without
/// a future, so the result type needn't be [`Send`]. What the generated sync
/// repository methods call; also `rupa::sync::complete_now`.
///
/// Unlike [`Execute::execute`](crate::exec::Execute::execute) it takes any
/// [`Connection`] of the sync mode, including a repository's, and runs the
/// query as a repository method does, with its `#[loaded]` fields and paging.
///
/// ```
/// # #[cfg(feature = "sync")] {
/// use rupa_core::connection::Connection;
/// use rupa_core::query::{Query, QueryResult};
/// use rupa_core::exec::Immediate;
///
/// fn run<C, R>(conn: &C, query: Query<R>) -> Result<R, C::Error>
/// where
///     C: Connection<Mode = Immediate>,
///     R: QueryResult,
/// {
///     rupa_core::sync::complete_now(conn, query)
/// }
/// # }
/// ```
#[cfg(feature = "sync")]
pub fn complete_now<C, R>(connection: &C, query: Query<R>) -> Result<R, C::Error>
where
    C: Connection<Mode = Immediate> + ?Sized,
    R: QueryResult,
{
    connection.complete_now(query, ())
}

/// Runs the statement built once in `query` with `values` on a sync
/// `connection` and decodes its result: what sync repository methods whose
/// statement doesn't depend on their values do; not public API. `values`
/// is a lookup's key, which may identify no row ([`ResultError::Key`]);
/// other methods' values are always `Ok`. Rows with `#[loaded]` fields run
/// more statements: the call's values are put in place of the slots and the
/// query runs as any query does ([`Connection::complete_now`]).
#[doc(hidden)]
#[cfg(feature = "sync")]
pub fn complete_static_now<C, R>(
    connection: &C,
    query: &StaticQuery<R>,
    values: Result<&[ValueRef<'_>], KeyError>,
) -> Result<R, C::Error>
where
    C: Connection<Mode = Immediate> + ?Sized,
    R: QueryResult,
{
    let built = query.query();

    built.ensure_runnable()?;

    let values = values.map_err(ResultError::Key)?;

    if built.loads().is_some() {
        let owned = built.bind_slots(values).map_err(ResultError::from)?;

        return connection.complete_now(owned, ());
    }

    let outcome = crate::exec::now(connection.run_bound(query.bind(values), built.expect()))?;

    Ok(outcome.decode_for(built)?)
}

/// [`complete_static_now`] on a connection of either mode: what async
/// repository methods whose statement doesn't depend on their values do;
/// not public API.
#[doc(hidden)]
pub fn complete_static<'a, C, R>(
    connection: &'a C,
    query: &'a StaticQuery<R>,
    values: Result<&'a [ValueRef<'a>], KeyError>,
) -> impl Future<Output = Result<R, C::Error>> + Send + 'a
where
    C: Connection + ?Sized,
    R: QueryResult + Send,
{
    let built = query.query();
    let start = built
        .ensure_runnable()
        .and_then(|()| values.map_err(ResultError::Key))
        .and_then(|values| match built.loads() {
            None => Ok(Start::Bound(
                connection.run_bound(query.bind(values), built.expect()),
            )),
            Some(_) => Ok(Start::Owned(connection.complete(built.bind_slots(values)?))),
        });

    async move {
        match start? {
            Start::Bound(run) => Ok(run.await?.decode_for(built)?),
            Start::Owned(complete) => complete.await,
        }
    }
}

/// Runs `write` on a connection of either mode, all or nothing: what a
/// repository's methods that write models with nested rows do. Not public
/// API.
#[doc(hidden)]
#[cfg(any(feature = "sync", feature = "async"))]
pub async fn complete_write<C, R, W>(connection: &C, write: Write<R, W>) -> Result<R, C::Error>
where
    C: Connection + Sync + ?Sized,
    R: Send,
{
    let mut program = write.finished();

    connection.run_script(&mut program).await?;

    Ok(program.into_result())
}

/// [`complete_write`] on a blocking `connection`, which needn't be [`Sync`].
/// Not public API.
#[doc(hidden)]
#[cfg(feature = "sync")]
pub fn complete_write_now<C, R, W>(connection: &C, write: Write<R, W>) -> Result<R, C::Error>
where
    C: Connection<Mode = Immediate> + ?Sized,
    R: Send,
{
    let mut program = write.finished();

    crate::exec::now(connection.run_script(&mut program))?;

    Ok(program.into_result())
}

/// How [`complete_static`] runs a call: the statement built once with the
/// call's values bound to it, or, for rows with `#[loaded]` fields, a query
/// of its own ([`Query::bind_slots`]). Both futures are made before the
/// returned one, which then holds no `&C` across an await.
enum Start<B, O> {
    Bound(B),
    Owned(O),
}
