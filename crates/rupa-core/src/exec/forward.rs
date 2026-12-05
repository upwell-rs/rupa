//! Executors and transaction openers forwarded through references and smart
//! pointers: `&E`, `&mut E`, `Box<E>`, `Rc<E>` and `Arc<E>` run statements,
//! stream and open transactions exactly as `E` does.

#[cfg(feature = "async")]
use std::future::Future;
#[cfg(any(feature = "sync", feature = "async"))]
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(feature = "async")]
use super::Awaited;
use super::Engine;
#[cfg(feature = "sync")]
use super::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use super::Outcome;
#[cfg(feature = "async")]
use crate::asynchronous;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::connection::DynPortal;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::ir::Statement;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::prepared::Bound;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::{Expect, Query, QueryResult};
#[cfg(feature = "sync")]
use crate::sync;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::tx::TxOptions;

macro_rules! forward {
    ($($wrapper:ty),* $(,)?) => {$(
        impl<E: Engine + ?Sized> Engine for $wrapper {
            type Mode = E::Mode;
        }

        #[cfg(feature = "sync")]
        impl<E: sync::Executor + ?Sized> sync::Executor for $wrapper {
            type Dialect = E::Dialect;
            type Error = E::Error;

            fn dialect(&self) -> &E::Dialect {
                (**self).dialect()
            }

            fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, E::Error> {
                (**self).execute(statement, expect)
            }

            fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, E::Error> {
                (**self).execute_bound(bound, expect)
            }

            fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, E::Error> {
                (**self).run(query)
            }

            fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
                (**self).portal()
            }
        }

        #[cfg(feature = "sync")]
        impl<E: sync::Portal + ?Sized> sync::Portal for $wrapper {
            type Cursor<'c>
                = E::Cursor<'c>
            where
                Self: 'c;

            fn cursor<'c>(
                &'c self,
                statement: Statement,
                expect: Expect,
                batch: Option<NonZeroUsize>,
            ) -> Result<E::Cursor<'c>, E::Error> {
                (**self).cursor(statement, expect, batch)
            }

            fn snapshot_cursor<'c>(
                &'c self,
                statement: Statement,
                expect: Expect,
                batch: Option<NonZeroUsize>,
            ) -> Result<E::Cursor<'c>, E::Error> {
                (**self).snapshot_cursor(statement, expect, batch)
            }
        }

        #[cfg(feature = "sync")]
        impl<E: sync::Transactional + ?Sized> sync::Transactional for $wrapper {
            type Tx<'t>
                = E::Tx<'t>
            where
                Self: 't;

            fn begin_with(&self, options: TxOptions) -> Result<E::Tx<'_>, E::Error> {
                (**self).begin_with(options)
            }
        }

        #[cfg(feature = "async")]
        impl<E: asynchronous::Executor + ?Sized> asynchronous::Executor for $wrapper
        where
            Self: Send + Sync,
        {
            type Dialect = E::Dialect;
            type Error = E::Error;

            fn dialect(&self) -> &E::Dialect {
                (**self).dialect()
            }

            fn execute(
                &self,
                statement: &Statement,
                expect: Expect,
            ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
                (**self).execute(statement, expect)
            }

            fn execute_bound(
                &self,
                bound: Bound<'_>,
                expect: Expect,
            ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
                (**self).execute_bound(bound, expect)
            }

            fn run<R: QueryResult + Send>(
                &self,
                query: Query<R>,
            ) -> impl Future<Output = Result<R, E::Error>> + Send {
                (**self).run(query)
            }

            fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
                (**self).portal()
            }
        }

        #[cfg(feature = "async")]
        impl<E: asynchronous::Portal + ?Sized> asynchronous::Portal for $wrapper
        where
            Self: Send + Sync,
        {
            type Cursor<'c>
                = E::Cursor<'c>
            where
                Self: 'c;

            fn cursor<'c>(
                &'c self,
                statement: Statement,
                expect: Expect,
                batch: Option<NonZeroUsize>,
            ) -> Result<E::Cursor<'c>, E::Error> {
                (**self).cursor(statement, expect, batch)
            }

            fn snapshot_cursor<'c>(
                &'c self,
                statement: Statement,
                expect: Expect,
                batch: Option<NonZeroUsize>,
            ) -> Result<E::Cursor<'c>, E::Error> {
                (**self).snapshot_cursor(statement, expect, batch)
            }
        }

        #[cfg(feature = "async")]
        impl<E: asynchronous::Transactional + ?Sized> asynchronous::Transactional for $wrapper
        where
            Self: Send + Sync,
        {
            type Tx<'t>
                = E::Tx<'t>
            where
                Self: 't;

            fn begin_with(
                &self,
                options: TxOptions,
            ) -> impl Future<Output = Result<E::Tx<'_>, E::Error>> + Send {
                (**self).begin_with(options)
            }
        }
    )*};
}

forward!(&E, &mut E, Box<E>, Rc<E>, Arc<E>);
