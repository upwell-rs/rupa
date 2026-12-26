//! [`Run`]: what a repository method that writes a value runs, a query or a
//! write of a model with nested rows, on the connections repositories have.

use std::future::Future;

use crate::connection::{Connection, DynConnection, complete_static, complete_write};
#[cfg(feature = "sync")]
use crate::connection::{
    complete_dyn, complete_now, complete_static_dyn, complete_static_now, complete_write_dyn,
    complete_write_now,
};
#[cfg(feature = "async")]
use crate::connection::{
    complete_dyn_awaited, complete_static_dyn_awaited, complete_write_dyn_awaited,
};
use crate::error::DatabaseError;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
use crate::exec::Write;
use crate::key::KeyError;
use crate::prepared::{RowRefs, StaticQuery};
use crate::query::{Query, QueryResult};

/// What a repository method runs for a result `R`, on each connection a
/// repository has. A future runs nothing before it is polled. Generated
/// code's; not public API.
#[doc(hidden)]
pub trait Run<R>: Sized {
    /// Runs it on a connection of either mode, awaited.
    fn run<C>(self, connection: &C) -> impl Future<Output = Result<R, C::Error>> + Send
    where
        C: Connection + Sync + ?Sized,
        R: Send;

    /// Runs it on a sync connection, without a future.
    #[cfg(feature = "sync")]
    fn run_now<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection<Mode = Immediate> + ?Sized;

    /// Runs it on a borrowed sync connection.
    #[cfg(feature = "sync")]
    fn run_dyn(self, connection: &dyn DynConnection<Immediate>) -> Result<R, DatabaseError>;

    /// Runs it on a borrowed async connection.
    #[cfg(feature = "async")]
    fn run_dyn_awaited(
        self,
        connection: &dyn DynConnection<Awaited>,
    ) -> impl Future<Output = Result<R, DatabaseError>> + Send
    where
        R: Send;
}

impl<R: QueryResult> Run<R> for Query<R> {
    async fn run<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection + Sync + ?Sized,
        R: Send,
    {
        connection.complete(self).await
    }

    #[cfg(feature = "sync")]
    fn run_now<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection<Mode = Immediate> + ?Sized,
    {
        complete_now(connection, self)
    }

    #[cfg(feature = "sync")]
    fn run_dyn(self, connection: &dyn DynConnection<Immediate>) -> Result<R, DatabaseError> {
        complete_dyn(connection, self)
    }

    #[cfg(feature = "async")]
    fn run_dyn_awaited(
        self,
        connection: &dyn DynConnection<Awaited>,
    ) -> impl Future<Output = Result<R, DatabaseError>> + Send
    where
        R: Send,
    {
        complete_dyn_awaited(connection, self)
    }
}

impl<R: Send, W> Run<R> for Write<R, W> {
    fn run<C>(self, connection: &C) -> impl Future<Output = Result<R, C::Error>> + Send
    where
        C: Connection + Sync + ?Sized,
    {
        complete_write(connection, self)
    }

    #[cfg(feature = "sync")]
    fn run_now<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection<Mode = Immediate> + ?Sized,
    {
        complete_write_now(connection, self)
    }

    #[cfg(feature = "sync")]
    fn run_dyn(self, connection: &dyn DynConnection<Immediate>) -> Result<R, DatabaseError> {
        complete_write_dyn(connection, self)
    }

    #[cfg(feature = "async")]
    fn run_dyn_awaited(
        self,
        connection: &dyn DynConnection<Awaited>,
    ) -> impl Future<Output = Result<R, DatabaseError>> + Send {
        complete_write_dyn_awaited(connection, self)
    }
}

/// One call of a statement built once: the statement, and the row it binds.
/// Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct Call<'q, 'v, R> {
    pub(super) query: &'q StaticQuery<R>,
    pub(super) row: Result<RowRefs<'v>, KeyError>,
}

impl<R: QueryResult> Run<R> for Call<'_, '_, R> {
    async fn run<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection + Sync + ?Sized,
        R: Send,
    {
        complete_static(connection, self.query, RowRefs::slice(&self.row)).await
    }

    #[cfg(feature = "sync")]
    fn run_now<C>(self, connection: &C) -> Result<R, C::Error>
    where
        C: Connection<Mode = Immediate> + ?Sized,
    {
        complete_static_now(connection, self.query, RowRefs::slice(&self.row))
    }

    #[cfg(feature = "sync")]
    fn run_dyn(self, connection: &dyn DynConnection<Immediate>) -> Result<R, DatabaseError> {
        complete_static_dyn(connection, self.query, RowRefs::slice(&self.row))
    }

    #[cfg(feature = "async")]
    async fn run_dyn_awaited(
        self,
        connection: &dyn DynConnection<Awaited>,
    ) -> Result<R, DatabaseError>
    where
        R: Send,
    {
        complete_static_dyn_awaited(connection, self.query, RowRefs::slice(&self.row)).await
    }
}
